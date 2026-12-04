#if defined(_WIN32)

#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif

#include "platform/windows/platform_uninstaller_win_internal.h"
#include "core/path_safety.h"

#include <windows.h>
#include <sddl.h>
#include <shlwapi.h>

#include <algorithm>
#include <chrono>
#include <cstring>
#include <cwctype>
#include <filesystem>
#include <fstream>
#include <set>
#include <sstream>
#include <string>
#include <vector>

extern "C" {

typedef void (*jc_appx_enum_cb_t)(
    void* ctx,
    const wchar_t* package_full_name,
    const wchar_t* short_name,
    const wchar_t* display_name_raw,
    const wchar_t* publisher_raw,
    const wchar_t* install_location,
    const wchar_t* logo_rel,
    const wchar_t* version_str,
    int is_framework
);

void jc_win_enum_appx_packages(const wchar_t* user_sid, jc_appx_enum_cb_t cb, void* ctx);

int jc_win_remove_appx_package(
    const wchar_t* package_full_name,
    unsigned int timeout_ms,
    const volatile int* cancel_token,
    int* out_launched,
    int* out_exited,
    int* out_exit_code,
    int* out_timed_out,
    int* out_cancelled,
    wchar_t* out_msg_buf,
    size_t out_msg_cap
);

} // extern "C"

namespace junkscleaner::platform::win_internal {

namespace {

template <size_t N>
void copy_w_to_utf8(char (&dst)[N], const std::wstring& src) {
    std::string u8 = wide_to_utf8(src);
    std::memset(dst, 0, N);
    if (!u8.empty()) {
        const size_t n = (std::min)(u8.size(), N - 1);
        std::memcpy(dst, u8.data(), n);
    }
}

std::wstring resolve_indirect_ms_resource(const std::wstring& pkg_full_name, const std::wstring& val) {
    if (val.empty()) return {};
    if (val.rfind(L"ms-resource:", 0) != 0) {
        return val;
    }
    if (pkg_full_name.empty()) {
        return {};
    }
    static HMODULE h_shlwapi = LoadLibraryW(L"shlwapi.dll");
    typedef HRESULT(WINAPI* SHLoadIndirectStringFn)(LPCWSTR, LPWSTR, UINT, void**);
    static SHLoadIndirectStringFn pfn_load = h_shlwapi
        ? reinterpret_cast<SHLoadIndirectStringFn>(
              reinterpret_cast<void*>(GetProcAddress(h_shlwapi, "SHLoadIndirectString")))
        : nullptr;
    if (!pfn_load) {
        return {};
    }

    std::wstring query = L"@{" + pkg_full_name + L"?" + val + L"}";
    WCHAR out[512] = {0};
    if (SUCCEEDED(pfn_load(query.c_str(), out, 512, nullptr)) && out[0] != L'\0') {
        return trim_w(out);
    }
    return {};
}

std::string extract_xml_tag_text(const std::string& xml, const char* tag) {
    std::string open = std::string("<") + tag + ">";
    std::string close = std::string("</") + tag + ">";
    size_t p1 = xml.find(open);
    if (p1 == std::string::npos) return {};
    p1 += open.size();
    size_t p2 = xml.find(close, p1);
    if (p2 == std::string::npos || p2 <= p1) return {};
    return xml.substr(p1, p2 - p1);
}

std::wstring find_scaled_png_asset(const std::filesystem::path& install_dir, const std::wstring& rel_logo) {
    if (install_dir.empty() || rel_logo.empty()) return {};
    std::error_code ec;
    std::filesystem::path direct = install_dir / rel_logo;
    if (std::filesystem::exists(direct, ec) && std::filesystem::is_regular_file(direct, ec)) {
        return direct.wstring();
    }
    // Check common WindowsApps scale suffixes (.scale-100.png, .scale-125.png, .scale-150.png, .scale-200.png)
    std::filesystem::path parent = direct.parent_path();
    std::wstring stem = direct.stem().wstring();
    std::wstring ext = direct.extension().wstring();
    if (!ext.empty() && std::filesystem::exists(parent, ec) && std::filesystem::is_directory(parent, ec)) {
        for (const wchar_t* suf : {L".scale-100", L".scale-125", L".scale-150", L".scale-200", L".targetsize-48", L".targetsize-32"}) {
            std::filesystem::path cand = parent / (stem + suf + ext);
            if (std::filesystem::exists(cand, ec) && std::filesystem::is_regular_file(cand, ec)) {
                return cand.wstring();
            }
        }
    }
    return {};
}

bool is_hex_32(const std::wstring& s) {
    if (s.size() != 32) return false;
    for (wchar_t c : s) {
        if (!std::iswxdigit(c)) return false;
    }
    return true;
}

std::vector<std::wstring> split_reg_segments(const std::wstring& p) {
    std::vector<std::wstring> out;
    std::wstringstream ss(p);
    std::wstring seg;
    while (std::getline(ss, seg, L'\\')) {
        if (!seg.empty()) {
            out.push_back(seg);
        }
    }
    return out;
}

HKEY reg_hive_root(jc_reg_hive_t hive, REGSAM& out_wow64) {
    out_wow64 = 0;
    switch (hive) {
    case JC_REG_HIVE_HKLM_64:
        out_wow64 = KEY_WOW64_64KEY;
        return HKEY_LOCAL_MACHINE;
    case JC_REG_HIVE_HKLM_32:
        out_wow64 = KEY_WOW64_32KEY;
        return HKEY_LOCAL_MACHINE;
    case JC_REG_HIVE_HKCU_64:
        out_wow64 = KEY_WOW64_64KEY;
        return HKEY_CURRENT_USER;
    case JC_REG_HIVE_HKCU_32:
        out_wow64 = KEY_WOW64_32KEY;
        return HKEY_CURRENT_USER;
    case JC_REG_HIVE_HKCR:
        return HKEY_CLASSES_ROOT;
    default:
        return nullptr;
    }
}

bool reg_key_exists(HKEY root, REGSAM wow64, const std::wstring& subkey) {
    HKEY h = nullptr;
    if (RegOpenKeyExW(root, subkey.c_str(), 0, KEY_READ | wow64, &h) == ERROR_SUCCESS) {
        RegCloseKey(h);
        return true;
    }
    return false;
}

bool reg_value_exists(HKEY root, REGSAM wow64, const std::wstring& subkey, const std::wstring& val_name) {
    HKEY h = nullptr;
    if (RegOpenKeyExW(root, subkey.c_str(), 0, KEY_READ | wow64, &h) != ERROR_SUCCESS) {
        return false;
    }
    LSTATUS st = RegQueryValueExW(h, val_name.c_str(), nullptr, nullptr, nullptr, nullptr);
    RegCloseKey(h);
    return st == ERROR_SUCCESS;
}

void push_reg_item(
    std::vector<jc_registry_leftover_item_t>& out_items,
    std::set<std::wstring>& seen,
    jc_reg_hive_t hive,
    bool is_value,
    const std::wstring& key_path,
    const std::wstring& value_name,
    const std::wstring& reason,
    const wchar_t* test_override
) {
    jc_registry_leftover_item_t item{};
    item.hive = static_cast<uint32_t>(hive);
    item.is_value = is_value ? 1U : 0U;
    copy_w_to_utf8(item.key_path, key_path);
    copy_w_to_utf8(item.value_name, value_name);
    copy_w_to_utf8(item.reason, reason);

    if (!is_safe_registry_target(item, test_override)) {
        return;
    }
    std::wstring uniq = std::to_wstring(item.hive) + L"|" +
                        (is_value ? L"V|" : L"K|") +
                        to_lower_w(key_path) + L"|" + to_lower_w(value_name);
    if (seen.insert(uniq).second) {
        out_items.push_back(item);
    }
}

} // namespace

std::wstring get_current_user_sid_w() {
    HANDLE token = nullptr;
    if (!OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &token)) {
        return {};
    }
    DWORD size = 0;
    GetTokenInformation(token, TokenUser, nullptr, 0, &size);
    std::wstring result;
    if (size > 0) {
        std::vector<BYTE> buf(size);
        if (GetTokenInformation(token, TokenUser, buf.data(), size, &size)) {
            auto* tu = reinterpret_cast<TOKEN_USER*>(buf.data());
            LPWSTR sid_str = nullptr;
            if (ConvertSidToStringSidW(tu->User.Sid, &sid_str) && sid_str) {
                result = sid_str;
                LocalFree(sid_str);
            }
        }
    }
    CloseHandle(token);
    return result;
}

std::wstring unsquish_msi_guid(const std::wstring& sq) {
    if (!is_hex_32(sq)) return {};
    // MSI Darwin GUID nibble reversal per standard Windows Installer format:
    // Group 1 (8): reverse chars 0..7
    // Group 2 (4): reverse chars 8..11
    // Group 3 (4): reverse chars 12..15
    // Group 4 (4): swap bytes 16..19 -> [17,16,19,18]
    // Group 5 (12): swap bytes 20..31 pairwise
    std::wstring g = L"{";
    for (int i = 7; i >= 0; --i) g.push_back(sq[static_cast<size_t>(i)]);
    g.push_back(L'-');
    for (int i = 11; i >= 8; --i) g.push_back(sq[static_cast<size_t>(i)]);
    g.push_back(L'-');
    for (int i = 15; i >= 12; --i) g.push_back(sq[static_cast<size_t>(i)]);
    g.push_back(L'-');
    for (int i = 16; i < 20; i += 2) {
        g.push_back(sq[static_cast<size_t>(i + 1)]);
        g.push_back(sq[static_cast<size_t>(i)]);
    }
    g.push_back(L'-');
    for (int i = 20; i < 32; i += 2) {
        g.push_back(sq[static_cast<size_t>(i + 1)]);
        g.push_back(sq[static_cast<size_t>(i)]);
    }
    g.push_back(L'}');
    return g;
}

std::wstring squish_msi_guid(const std::wstring& guid) {
    std::wstring clean;
    for (wchar_t c : guid) {
        if (std::iswxdigit(c)) clean.push_back(static_cast<wchar_t>(std::towupper(c)));
    }
    if (clean.size() != 32) return {};
    std::wstring sq;
    for (int i = 7; i >= 0; --i) sq.push_back(clean[static_cast<size_t>(i)]);
    for (int i = 11; i >= 8; --i) sq.push_back(clean[static_cast<size_t>(i)]);
    for (int i = 15; i >= 12; --i) sq.push_back(clean[static_cast<size_t>(i)]);
    for (int i = 16; i < 32; i += 2) {
        sq.push_back(clean[static_cast<size_t>(i + 1)]);
        sq.push_back(clean[static_cast<size_t>(i)]);
    }
    return sq;
}

void enumerate_msi_userdata(
    bool include_system_components,
    bool calculate_missing_sizes,
    std::vector<AppRecord>& out_records
) {
    std::vector<std::wstring> sids;
    std::wstring cur_sid = get_current_user_sid_w();
    if (!cur_sid.empty()) sids.push_back(cur_sid);
    if (cur_sid != L"S-1-5-18") sids.push_back(L"S-1-5-18");

    for (const auto& sid : sids) {
        std::wstring prod_root =
            L"SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Installer\\UserData\\" +
            sid + L"\\Products";
        HKEY h_prods = nullptr;
        if (RegOpenKeyExW(HKEY_LOCAL_MACHINE, prod_root.c_str(), 0,
                          KEY_READ | KEY_WOW64_64KEY, &h_prods) != ERROR_SUCCESS) {
            continue;
        }

        DWORD count = 0;
        DWORD max_len = 0;
        if (RegQueryInfoKeyW(h_prods, nullptr, nullptr, nullptr, &count, &max_len,
                             nullptr, nullptr, nullptr, nullptr, nullptr, nullptr) == ERROR_SUCCESS) {
            std::vector<wchar_t> name_buf(max_len + 4, L'\0');
            for (DWORD i = 0; i < count; ++i) {
                DWORD nlen = max_len + 2;
                if (RegEnumKeyExW(h_prods, i, name_buf.data(), &nlen,
                                  nullptr, nullptr, nullptr, nullptr) != ERROR_SUCCESS) {
                    continue;
                }
                std::wstring sq(name_buf.data(), nlen);
                std::wstring props_sub = sq + L"\\InstallProperties";
                HKEY h_props = nullptr;
                if (RegOpenKeyExW(h_prods, props_sub.c_str(), 0,
                                  KEY_READ | KEY_WOW64_64KEY, &h_props) != ERROR_SUCCESS) {
                    continue;
                }

                std::wstring dname = read_reg_string(h_props, L"DisplayName");
                if (!dname.empty()) {
                    DWORD sys_comp = 0;
                    bool is_sys = read_reg_dword(h_props, L"SystemComponent", sys_comp) && sys_comp == 1;
                    if (include_system_components || !is_sys) {
                        AppRecord rec;
                        std::wstring guid = unsquish_msi_guid(sq);
                        rec.subkey_name = sq;
                        rec.product_code = guid;
                        rec.app_id = L"MSI\\" + sid + L"\\" + sq;
                        rec.registry_key_path = prod_root + L"\\" + sq;
                        rec.hive = JC_HIVE_MSI_USERDATA;
                        rec.reg_hive = JC_REG_HIVE_HKLM_64;
                        rec.display_name = dname;
                        rec.publisher = read_reg_string(h_props, L"Publisher");
                        rec.display_version = read_reg_string(h_props, L"DisplayVersion");
                        rec.install_date = read_reg_string(h_props, L"InstallDate");
                        rec.display_icon = read_reg_string(h_props, L"DisplayIcon");
                        rec.uninstall_string = read_reg_string(h_props, L"UninstallString");
                        rec.is_windows_installer = true;
                        rec.is_system_component = is_sys;
                        if (rec.uninstall_string.empty() && !guid.empty()) {
                            rec.uninstall_string = L"msiexec.exe /X" + guid;
                        }
                        rec.can_uninstall = !rec.uninstall_string.empty();
                        rec.installer_type = JC_INSTALLER_MSI;

                        std::wstring raw_loc = read_reg_string(h_props, L"InstallLocation");
                        rec.install_location = find_safe_install_location(
                            raw_loc, rec.uninstall_string, rec.display_icon,
                            rec.display_name, rec.publisher
                        );
                        DWORD size_kb = 0;
                        if (read_reg_dword(h_props, L"EstimatedSize", size_kb)) {
                            rec.estimated_size_bytes = static_cast<uint64_t>(size_kb) * 1024ULL;
                        } else if (calculate_missing_sizes && !rec.install_location.empty()) {
                            rec.estimated_size_bytes = calculate_dir_size_bounded(rec.install_location);
                        }
                        rec.resolved_icon_source = resolve_icon_source(
                            rec.display_icon, rec.install_location, rec.uninstall_string,
                            rec.display_name, guid.empty() ? sq : guid, true
                        );
                        out_records.push_back(std::move(rec));
                    }
                }
                RegCloseKey(h_props);
            }
        }
        RegCloseKey(h_prods);
    }
}

struct StoreEnumCtx {
    bool include_system_components;
    std::vector<AppRecord>* out_records;
};

static void on_appx_package(
    void* raw_ctx,
    const wchar_t* pkg_full_raw,
    const wchar_t* short_raw,
    const wchar_t* dname_raw,
    const wchar_t* pub_raw,
    const wchar_t* loc_raw,
    const wchar_t* logo_raw,
    const wchar_t* ver_raw,
    int is_framework
) {
    auto* ctx = static_cast<StoreEnumCtx*>(raw_ctx);
    std::wstring full_name = pkg_full_raw ? pkg_full_raw : L"";
    std::wstring short_name = short_raw ? short_raw : L"";
    std::wstring dname = dname_raw ? dname_raw : L"";
    std::wstring pub_name = pub_raw ? pub_raw : L"";
    std::wstring inst_loc = loc_raw ? loc_raw : L"";
    std::wstring logo_rel = logo_raw ? logo_raw : L"";
    std::wstring version_str = ver_raw ? ver_raw : L"";

    if ((dname.empty() || logo_rel.empty()) && !inst_loc.empty()) {
        std::filesystem::path man_path = std::filesystem::path(inst_loc) / L"AppxManifest.xml";
        std::ifstream mf(man_path);
        if (mf.is_open()) {
            std::ostringstream ss;
            ss << mf.rdbuf();
            std::string xml = ss.str();
            if (dname.empty()) dname = utf8_to_wide(extract_xml_tag_text(xml, "DisplayName").c_str());
            if (pub_name.empty()) pub_name = utf8_to_wide(extract_xml_tag_text(xml, "PublisherDisplayName").c_str());
            if (logo_rel.empty()) logo_rel = utf8_to_wide(extract_xml_tag_text(xml, "Logo").c_str());
        }
    }

    dname = resolve_indirect_ms_resource(full_name, dname);
    pub_name = resolve_indirect_ms_resource(full_name, pub_name);
    if (dname.empty()) {
        dname = short_name;
    }

    bool is_sys = (is_framework != 0);
    if (!is_sys && !ctx->include_system_components) {
        std::wstring ln = to_lower_w(short_name);
        if (ln.rfind(L"microsoft.vclibs", 0) == 0 ||
            ln.rfind(L"microsoft.net.", 0) == 0 ||
            ln.rfind(L"microsoft.ui.xaml", 0) == 0 ||
            ln.rfind(L"microsoft.windowsappruntime", 0) == 0 ||
            ln.rfind(L"microsoft.services.store", 0) == 0 ||
            ln.rfind(L"microsoftwindows.", 0) == 0) {
            is_sys = true;
        }
    }

    if (full_name.empty() || dname.empty() || (!ctx->include_system_components && is_sys)) {
        return;
    }

    AppRecord rec;
    rec.app_id = L"APPX\\" + full_name;
    rec.package_full_name = full_name;
    rec.subkey_name = short_name;
    rec.display_name = dname;
    rec.publisher = pub_name;
    rec.display_version = version_str;
    rec.install_location = inst_loc;
    rec.installer_type = JC_INSTALLER_APPX;
    rec.hive = JC_HIVE_APPX;
    rec.is_store_app = true;
    rec.is_system_component = is_sys;
    rec.can_uninstall = true;

    if (!logo_rel.empty() && !inst_loc.empty()) {
        while (!logo_rel.empty() && (logo_rel.front() == L'/' || logo_rel.front() == L'\\')) {
            logo_rel.erase(logo_rel.begin());
        }
        rec.resolved_icon_source = find_scaled_png_asset(inst_loc, logo_rel);
    }
    ctx->out_records->push_back(std::move(rec));
}

void enumerate_store_apps(
    bool include_system_components,
    std::vector<AppRecord>& out_records
) {
    std::wstring sid = get_current_user_sid_w();
    StoreEnumCtx ctx{include_system_components, &out_records};
    jc_win_enum_appx_packages(sid.empty() ? nullptr : sid.c_str(), on_appx_package, &ctx);
}

jc_status_t remove_store_app_package(
    const wchar_t* package_full_name,
    uint32_t timeout_ms,
    const volatile int32_t* cancel_token,
    jc_uninstall_result_t* out_result
) {
    auto t0 = std::chrono::steady_clock::now();
    int launched = 0, exited = 0, exit_code = -1, timed_out = 0, cancelled = 0;
    wchar_t msg_buf[256] = {0};

    int rc = jc_win_remove_appx_package(
        package_full_name, timeout_ms,
        reinterpret_cast<const volatile int*>(cancel_token),
        &launched, &exited, &exit_code, &timed_out, &cancelled,
        msg_buf, 256
    );

    auto t1 = std::chrono::steady_clock::now();
    out_result->launched = launched ? 1U : 0U;
    out_result->exited = exited ? 1U : 0U;
    out_result->exit_code = static_cast<int32_t>(exit_code);
    out_result->timed_out = timed_out ? 1U : 0U;
    out_result->was_cancelled = cancelled ? 1U : 0U;
    out_result->duration_ms = static_cast<uint64_t>(
        std::chrono::duration_cast<std::chrono::milliseconds>(t1 - t0).count()
    );
    copy_w_to_utf8(out_result->message, msg_buf);

    switch (rc) {
    case 0: return JC_OK;
    case 1: return JC_ERROR_CANCELLED;
    case 2: return JC_ERROR_PERMISSION_DENIED;
    case 3: return JC_ERROR_UNSUPPORTED;
    default: return JC_ERROR_IO_ERROR;
    }
}

bool is_safe_registry_target(
    const jc_registry_leftover_item_t& item,
    const wchar_t* test_reg_root_override
) {
    const auto hive = static_cast<jc_reg_hive_t>(item.hive);
    if (hive == JC_REG_HIVE_UNKNOWN) return false;

    std::wstring kp = trim_w(utf8_to_wide(item.key_path));
    if (kp.empty() || kp.find(L'/') != std::wstring::npos || kp.find(L"..") != std::wstring::npos) {
        return false;
    }
    auto segs = split_reg_segments(kp);
    if (segs.empty()) return false;

    std::wstring norm_kp;
    for (size_t i = 0; i < segs.size(); ++i) {
        if (i > 0) norm_kp.push_back(L'\\');
        norm_kp += to_lower_w(segs[i]);
    }

    if (test_reg_root_override && test_reg_root_override[0] != L'\0') {
        if (hive != JC_REG_HIVE_HKCU_64 && hive != JC_REG_HIVE_HKCU_32) {
            return false;
        }
        auto base_segs = split_reg_segments(test_reg_root_override);
        if (base_segs.size() < 2) return false;
        std::wstring base_norm;
        for (size_t i = 0; i < base_segs.size(); ++i) {
            if (i > 0) base_norm.push_back(L'\\');
            base_norm += to_lower_w(base_segs[i]);
        }
        // Must sit strictly inside the test root (at least 1 segment deeper), never equal to test root
        return segs.size() > base_segs.size() &&
               norm_kp.rfind(base_norm + L"\\", 0) == 0;
    }

    // 1. Uninstall\<Subkey> (depth == 5)
    if (segs.size() == 5 &&
        norm_kp.rfind(L"software\\microsoft\\windows\\currentversion\\uninstall\\", 0) == 0 &&
        hive != JC_REG_HIVE_HKCR) {
        return true;
    }

    // 2. MSI Installer UserData\<SID>\Products\<32-hex> (depth == 7)
    if (hive == JC_REG_HIVE_HKLM_64 && segs.size() == 7 &&
        norm_kp.rfind(L"software\\microsoft\\windows\\currentversion\\installer\\userdata\\", 0) == 0 &&
        to_lower_w(segs[5]) == L"products" && is_hex_32(segs[6])) {
        return true;
    }

    // 3. HKCR\Installer\Products\<32-hex> (depth == 3)
    if (hive == JC_REG_HIVE_HKCR && segs.size() == 3 &&
        to_lower_w(segs[0]) == L"installer" && to_lower_w(segs[1]) == L"products" &&
        is_hex_32(segs[2])) {
        return true;
    }

    // 4. App Paths\<foo.exe> (depth == 6)
    if (segs.size() == 6 &&
        norm_kp.rfind(L"software\\microsoft\\windows\\currentversion\\app paths\\", 0) == 0 &&
        hive != JC_REG_HIVE_HKCR) {
        std::wstring leaf = to_lower_w(segs[5]);
        return leaf.size() > 4 && leaf.rfind(L".exe") == leaf.size() - 4;
    }

    // 5. SOFTWARE\<App> or SOFTWARE\<Publisher>\<App> (depth >= 2)
    if (hive != JC_REG_HIVE_HKCR && segs.size() >= 2 && to_lower_w(segs[0]) == L"software") {
        std::wstring s1 = to_lower_w(segs[1]);
        if (is_generic_name_token(s1) || s1 == L"classes" || s1 == L"policies" ||
            s1 == L"clients" || s1 == L"registeredapplications" || s1 == L"wow6432node" ||
            s1 == L"odbc" || s1 == L"intel" || s1 == L"amd" || s1 == L"nvidia corporation") {
            return false;
        }
        return true;
    }

    return false;
}

} // namespace junkscleaner::platform::win_internal

namespace junkscleaner::platform {

using namespace junkscleaner::platform::win_internal;

bool is_fs_reg_fixture(const std::wstring& override_root) {
    return override_root.size() >= 3 && override_root[1] == L':' && override_root[2] == L'\\';
}

jc_status_t scan_app_registry_leftovers(
    const jc_registry_scan_options_t* options,
    std::vector<jc_registry_leftover_item_t>& out_items,
    bool& out_was_cancelled
) {
    out_items.clear();
    out_was_cancelled = false;

    const std::wstring app_name = trim_w(utf8_to_wide(options->app_name));
    const std::wstring publisher = trim_w(utf8_to_wide(options->publisher));
    const std::wstring install_loc = to_lower_w(trim_w(utf8_to_wide(options->install_location)));
    const std::wstring reg_key = trim_w(utf8_to_wide(options->registry_key_path));
    const std::wstring product_code = trim_w(utf8_to_wide(options->product_code));
    const std::wstring test_override = trim_w(utf8_to_wide(options->test_reg_root_override));
    const wchar_t* test_ptr = test_override.empty() ? nullptr : test_override.c_str();
    const bool include_own = (options->is_force_removal != 0);

    std::set<std::wstring> seen;

    if (!test_override.empty()) {
        std::wstring sw_app = test_override + L"\\" + app_name;
        std::wstring pub_app = (!publisher.empty() && !app_name.empty())
            ? (test_override + L"\\" + publisher + L"\\" + app_name) : L"";
        std::wstring uninst_sub = test_override + L"\\Uninstall\\" + app_name;

        if (is_fs_reg_fixture(test_override)) {
            std::error_code ec;
            if (!app_name.empty() && !is_generic_name_token(to_lower_w(app_name)) &&
                std::filesystem::is_directory(std::filesystem::path(sw_app), ec)) {
                push_reg_item(out_items, seen, JC_REG_HIVE_HKCU_64, false, sw_app, L"",
                              L"Application Settings Key", test_ptr);
            }
            if (!pub_app.empty() && !is_generic_name_token(to_lower_w(publisher)) &&
                std::filesystem::is_directory(std::filesystem::path(pub_app), ec)) {
                push_reg_item(out_items, seen, JC_REG_HIVE_HKCU_64, false, pub_app, L"",
                              L"Publisher/App Settings Key", test_ptr);
            }
            if (include_own &&
                std::filesystem::is_directory(std::filesystem::path(uninst_sub), ec)) {
                push_reg_item(out_items, seen, JC_REG_HIVE_HKCU_64, false, uninst_sub, L"",
                              L"Uninstall Registration Key", test_ptr);
            }
            return JC_OK;
        }

        // Test-isolated HKCU sandbox mode: never touches real HKLM/HKCU production keys
        HKEY h_test = nullptr;
        if (RegOpenKeyExW(HKEY_CURRENT_USER, test_override.c_str(), 0,
                          KEY_READ | KEY_WOW64_64KEY, &h_test) == ERROR_SUCCESS) {
            if (!app_name.empty() && !is_generic_name_token(to_lower_w(app_name)) &&
                reg_key_exists(HKEY_CURRENT_USER, KEY_WOW64_64KEY, sw_app)) {
                push_reg_item(out_items, seen, JC_REG_HIVE_HKCU_64, false, sw_app, L"",
                              L"Application Settings Key", test_ptr);
            }
            if (!pub_app.empty() && !is_generic_name_token(to_lower_w(publisher)) &&
                reg_key_exists(HKEY_CURRENT_USER, KEY_WOW64_64KEY, pub_app)) {
                push_reg_item(out_items, seen, JC_REG_HIVE_HKCU_64, false, pub_app, L"",
                              L"Publisher/App Settings Key", test_ptr);
            }
            if (include_own && reg_key_exists(HKEY_CURRENT_USER, KEY_WOW64_64KEY, uninst_sub)) {
                push_reg_item(out_items, seen, JC_REG_HIVE_HKCU_64, false, uninst_sub, L"",
                              L"Uninstall Registration Key", test_ptr);
            }
            RegCloseKey(h_test);
        }
        return JC_OK;
    }

    // 1. Registered Uninstall / UserData key if still present (always for Force Removal, or orphaned after uninstall)
    if (!reg_key.empty()) {
        jc_reg_hive_t r_hive = JC_REG_HIVE_UNKNOWN;
        if (options->source_hive == JC_HIVE_HKLM_64 || options->source_hive == JC_HIVE_MSI_USERDATA) {
            r_hive = JC_REG_HIVE_HKLM_64;
        } else if (options->source_hive == JC_HIVE_HKLM_32) {
            r_hive = JC_REG_HIVE_HKLM_32;
        } else if (options->source_hive == JC_HIVE_HKCU) {
            r_hive = JC_REG_HIVE_HKCU_64;
        }
        REGSAM w64 = 0;
        HKEY root = reg_hive_root(r_hive, w64);
        if (root && (include_own || reg_key_exists(root, w64, reg_key))) {
            if (reg_key_exists(root, w64, reg_key)) {
                push_reg_item(out_items, seen, r_hive, false, reg_key, L"",
                              include_own ? L"Uninstall Registration Key" : L"Orphaned Uninstall Key",
                              nullptr);
            }
        }
    }

    // 2. Windows Installer (MSI) traces for ProductCode
    if (!product_code.empty()) {
        std::wstring sq = squish_msi_guid(product_code);
        if (!sq.empty()) {
            std::wstring hkcr_prod = L"Installer\\Products\\" + sq;
            if (reg_key_exists(HKEY_CLASSES_ROOT, 0, hkcr_prod)) {
                push_reg_item(out_items, seen, JC_REG_HIVE_HKCR, false, hkcr_prod, L"",
                              L"MSI Product Class Entry", nullptr);
            }
            std::vector<std::wstring> sids;
            std::wstring cur_sid = get_current_user_sid_w();
            if (!cur_sid.empty()) sids.push_back(cur_sid);
            if (cur_sid != L"S-1-5-18") sids.push_back(L"S-1-5-18");
            for (const auto& sid : sids) {
                std::wstring uprod =
                    L"SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Installer\\UserData\\" +
                    sid + L"\\Products\\" + sq;
                if (reg_key_exists(HKEY_LOCAL_MACHINE, KEY_WOW64_64KEY, uprod)) {
                    push_reg_item(out_items, seen, JC_REG_HIVE_HKLM_64, false, uprod, L"",
                                  L"MSI Installer UserData Entry", nullptr);
                }
            }
        }
    }

    if (options->cancel_token && *options->cancel_token != 0) {
        out_was_cancelled = true;
        return JC_ERROR_CANCELLED;
    }

    // 3. Per-app Software\<AppName> and Software\<Publisher>\<AppName> across HKCU & HKLM (64 & 32-bit)
    const bool valid_app = app_name.size() >= 4 && !is_generic_name_token(to_lower_w(app_name));
    const bool valid_pub = publisher.size() >= 4 && !is_generic_name_token(to_lower_w(publisher));
    for (jc_reg_hive_t h : {JC_REG_HIVE_HKCU_64, JC_REG_HIVE_HKLM_64, JC_REG_HIVE_HKLM_32}) {
        REGSAM w64 = 0;
        HKEY root = reg_hive_root(h, w64);
        if (!root) continue;
        if (valid_app) {
            std::wstring kp = L"SOFTWARE\\" + app_name;
            if (reg_key_exists(root, w64, kp)) {
                push_reg_item(out_items, seen, h, false, kp, L"",
                              L"Application Registry Key", nullptr);
            }
        }
        if (valid_pub && valid_app) {
            std::wstring kp = L"SOFTWARE\\" + publisher + L"\\" + app_name;
            if (reg_key_exists(root, w64, kp)) {
                push_reg_item(out_items, seen, h, false, kp, L"",
                              L"Vendor/Application Registry Key", nullptr);
            }
        }
    }

    // 4. App Paths referencing the validated InstallLocation
    if (!install_loc.empty() && install_loc.size() >= 8) {
        for (jc_reg_hive_t h : {JC_REG_HIVE_HKLM_64, JC_REG_HIVE_HKLM_32, JC_REG_HIVE_HKCU_64}) {
            REGSAM w64 = 0;
            HKEY root = reg_hive_root(h, w64);
            if (!root) continue;
            const std::wstring ap_base = L"SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\App Paths";
            HKEY h_ap = nullptr;
            if (RegOpenKeyExW(root, ap_base.c_str(), 0, KEY_READ | w64, &h_ap) != ERROR_SUCCESS) {
                continue;
            }
            DWORD cnt = 0, mlen = 0;
            if (RegQueryInfoKeyW(h_ap, nullptr, nullptr, nullptr, &cnt, &mlen,
                                 nullptr, nullptr, nullptr, nullptr, nullptr, nullptr) == ERROR_SUCCESS) {
                std::vector<wchar_t> buf(mlen + 4, L'\0');
                for (DWORD i = 0; i < cnt; ++i) {
                    DWORD nlen = mlen + 2;
                    if (RegEnumKeyExW(h_ap, i, buf.data(), &nlen, nullptr, nullptr, nullptr, nullptr) != ERROR_SUCCESS) {
                        continue;
                    }
                    std::wstring exe_key(buf.data(), nlen);
                    HKEY h_sub = nullptr;
                    if (RegOpenKeyExW(h_ap, exe_key.c_str(), 0, KEY_READ | w64, &h_sub) == ERROR_SUCCESS) {
                        std::wstring def_val = to_lower_w(strip_quotes_w(read_reg_string(h_sub, nullptr)));
                        std::wstring path_val = to_lower_w(strip_quotes_w(read_reg_string(h_sub, L"Path")));
                        if ((!def_val.empty() && def_val.rfind(install_loc, 0) == 0) ||
                            (!path_val.empty() && path_val.rfind(install_loc, 0) == 0)) {
                            push_reg_item(out_items, seen, h, false, ap_base + L"\\" + exe_key, L"",
                                          L"App Paths Reference", nullptr);
                        }
                        RegCloseKey(h_sub);
                    }
                }
            }
            RegCloseKey(h_ap);
        }
    }

    return JC_OK;
}

jc_status_t execute_registry_cleanup(
    const jc_registry_clean_options_t* options,
    jc_cleanup_report_t* out_report
) {
    auto t0 = std::chrono::steady_clock::now();
    out_report->selected_count = options->item_count;
    out_report->deleted_count = 0;
    out_report->skipped_count = 0;
    out_report->failed_count = 0;
    out_report->actual_bytes_deleted = 0;
    out_report->was_cancelled = 0;

    const std::wstring test_override = trim_w(utf8_to_wide(options->test_reg_root_override));
    const wchar_t* test_ptr = test_override.empty() ? nullptr : test_override.c_str();
    bool was_cancelled = false;

    for (uint32_t i = 0; i < options->item_count; ++i) {
        if (options->cancel_token && *options->cancel_token != 0) {
            was_cancelled = true;
            break;
        }

        const auto& item = options->items[i];
        if (!is_safe_registry_target(item, test_ptr)) {
            out_report->skipped_count++;
            continue;
        }

        REGSAM wow64 = 0;
        HKEY root = reg_hive_root(static_cast<jc_reg_hive_t>(item.hive), wow64);
        if (!root) {
            out_report->skipped_count++;
            continue;
        }

        const std::wstring kp = trim_w(utf8_to_wide(item.key_path));
        const std::wstring vn = trim_w(utf8_to_wide(item.value_name));

        if (!test_override.empty() && is_fs_reg_fixture(test_override)) {
            std::error_code ec;
            std::filesystem::path target_p(kp);
            if (!std::filesystem::exists(target_p, ec)) {
                out_report->skipped_count++;
                continue;
            }
            if (options->is_dry_run != 0) {
                out_report->deleted_count++;
                continue;
            }
            std::filesystem::remove_all(target_p, ec);
            if (!ec) out_report->deleted_count++;
            else out_report->failed_count++;
            continue;
        }

        if (item.is_value != 0) {
            if (!reg_value_exists(root, wow64, kp, vn)) {
                out_report->skipped_count++;
                continue;
            }
            if (options->is_dry_run != 0) {
                out_report->deleted_count++;
                continue;
            }
            HKEY h_open = nullptr;
            LSTATUS st = RegOpenKeyExW(root, kp.c_str(), 0, KEY_SET_VALUE | wow64, &h_open);
            if (st == ERROR_SUCCESS) {
                LSTATUS dst = RegDeleteValueW(h_open, vn.c_str());
                RegCloseKey(h_open);
                if (dst == ERROR_SUCCESS) out_report->deleted_count++;
                else out_report->failed_count++;
            } else {
                out_report->failed_count++;
            }
        } else {
            if (!reg_key_exists(root, wow64, kp)) {
                out_report->skipped_count++;
                continue;
            }
            if (options->is_dry_run != 0) {
                out_report->deleted_count++;
                continue;
            }
            size_t slash = kp.rfind(L'\\');
            std::wstring parent_kp = (slash == std::wstring::npos) ? L"" : kp.substr(0, slash);
            std::wstring child_kp = (slash == std::wstring::npos) ? kp : kp.substr(slash + 1);
            HKEY h_parent = nullptr;
            LSTATUS ost = parent_kp.empty()
                ? ERROR_SUCCESS
                : RegOpenKeyExW(root, parent_kp.c_str(), 0, DELETE | KEY_ENUMERATE_SUB_KEYS | KEY_QUERY_VALUE | wow64, &h_parent);
            if (ost == ERROR_SUCCESS) {
                HKEY target_parent = parent_kp.empty() ? root : h_parent;
                LSTATUS dst = RegDeleteTreeW(target_parent, child_kp.c_str());
                if (h_parent) RegCloseKey(h_parent);
                if (dst == ERROR_SUCCESS) out_report->deleted_count++;
                else out_report->failed_count++;
            } else {
                out_report->failed_count++;
            }
        }
    }

    auto t1 = std::chrono::steady_clock::now();
    out_report->duration_ms = static_cast<uint64_t>(
        std::chrono::duration_cast<std::chrono::milliseconds>(t1 - t0).count()
    );
    if (was_cancelled) {
        out_report->was_cancelled = 1;
        return JC_ERROR_CANCELLED;
    }
    if (out_report->failed_count > 0 || out_report->skipped_count > 0) {
        return JC_ERROR_PARTIAL_SUCCESS;
    }
    return JC_OK;
}

} // namespace junkscleaner::platform

#endif // _WIN32
