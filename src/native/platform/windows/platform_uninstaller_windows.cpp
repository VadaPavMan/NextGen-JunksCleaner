#if defined(_WIN32)

#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif

#include "platform/platform_uninstaller.h"
#include "platform/windows/platform_uninstaller_win_internal.h"
#include "core/path_safety.h"

#include <windows.h>
#include <objbase.h>
#include <shellapi.h>
#include <shlobj.h>
#include <shobjidl.h>
#include <tlhelp32.h>

#include <algorithm>
#include <chrono>
#include <cwctype>
#include <cstring>
#include <fstream>
#include <map>
#include <set>
#include <sstream>
#include <string>
#include <vector>

namespace junkscleaner::platform {

namespace win_internal {

std::wstring utf8_to_wide(const char* utf8) {
    if (!utf8 || utf8[0] == '\0') {
        return {};
    }
    int len = MultiByteToWideChar(CP_UTF8, 0, utf8, -1, nullptr, 0);
    if (len <= 1) {
        return {};
    }
    std::wstring out(static_cast<size_t>(len - 1), L'\0');
    MultiByteToWideChar(CP_UTF8, 0, utf8, -1, out.data(), len);
    return out;
}

std::string wide_to_utf8(const std::wstring& wide) {
    if (wide.empty()) {
        return {};
    }
    int len = WideCharToMultiByte(
        CP_UTF8, 0, wide.data(), static_cast<int>(wide.size()),
        nullptr, 0, nullptr, nullptr
    );
    if (len <= 0) {
        return {};
    }
    std::string out(static_cast<size_t>(len), '\0');
    WideCharToMultiByte(
        CP_UTF8, 0, wide.data(), static_cast<int>(wide.size()),
        out.data(), len, nullptr, nullptr
    );
    return out;
}

template <size_t N>
void copy_wide_to_utf8_buf(char (&dst)[N], const std::wstring& src) {
    std::string utf8 = wide_to_utf8(src);
    std::memset(dst, 0, N);
    if (!utf8.empty()) {
        const size_t n = (std::min)(utf8.size(), N - 1);
        std::memcpy(dst, utf8.data(), n);
    }
}

std::wstring to_lower_w(std::wstring s) {
    for (wchar_t& ch : s) {
        ch = static_cast<wchar_t>(std::towlower(ch));
    }
    return s;
}

std::wstring trim_w(const std::wstring& s) {
    size_t start = 0;
    while (start < s.size() && std::iswspace(s[start])) {
        ++start;
    }
    size_t end = s.size();
    while (end > start && std::iswspace(s[end - 1])) {
        --end;
    }
    return s.substr(start, end - start);
}

std::wstring strip_quotes_w(std::wstring s) {
    s = trim_w(s);
    if (s.size() >= 2 && s.front() == L'"' && s.back() == L'"') {
        s = s.substr(1, s.size() - 2);
    }
    return trim_w(s);
}

std::wstring normalize_path_key(const std::filesystem::path& p) {
    std::error_code ec;
    auto norm = std::filesystem::weakly_canonical(p, ec);
    std::wstring s = ec ? p.lexically_normal().wstring() : norm.wstring();
    while (s.size() > 3 && (s.back() == L'\\' || s.back() == L'/')) {
        s.pop_back();
    }
    return to_lower_w(s);
}

std::wstring get_env_w(const wchar_t* name) {
    DWORD needed = GetEnvironmentVariableW(name, nullptr, 0);
    if (needed <= 1) {
        return {};
    }
    std::wstring buf(needed, L'\0');
    DWORD written = GetEnvironmentVariableW(name, buf.data(), needed);
    if (written == 0 || written >= needed) {
        return {};
    }
    buf.resize(written);
    return buf;
}

std::wstring get_known_folder_w(REFKNOWNFOLDERID fid) {
    PWSTR raw = nullptr;
    if (FAILED(SHGetKnownFolderPath(fid, 0, nullptr, &raw)) || !raw) {
        return {};
    }
    std::wstring result(raw);
    CoTaskMemFree(raw);
    return result;
}

std::vector<std::wstring> build_forbidden_install_roots() {
    std::vector<std::wstring> roots;
    auto add_dir = [&](const std::wstring& p) {
        if (!p.empty()) {
            roots.push_back(normalize_path_key(std::filesystem::path(p)));
        }
    };

    WCHAR win_dir[MAX_PATH] = {0};
    if (GetWindowsDirectoryW(win_dir, MAX_PATH) > 0) {
        std::filesystem::path wp(win_dir);
        add_dir(wp.wstring());
        add_dir((wp / L"System32").wstring());
        add_dir((wp / L"SysWOW64").wstring());
        add_dir((wp / L"WinSxS").wstring());
    }

    add_dir(get_env_w(L"ProgramFiles"));
    add_dir(get_env_w(L"ProgramFiles(x86)"));
    add_dir(get_env_w(L"ProgramW6432"));
    add_dir(get_env_w(L"CommonProgramFiles"));
    add_dir(get_env_w(L"CommonProgramFiles(x86)"));
    add_dir(get_env_w(L"ProgramData"));
    add_dir(get_env_w(L"ALLUSERSPROFILE"));
    add_dir(get_env_w(L"APPDATA"));
    add_dir(get_env_w(L"LOCALAPPDATA"));
    if (!get_env_w(L"LOCALAPPDATA").empty()) {
        add_dir((std::filesystem::path(get_env_w(L"LOCALAPPDATA")) / L"Programs").wstring());
    }
    add_dir(get_env_w(L"USERPROFILE"));
    add_dir(get_env_w(L"TEMP"));
    add_dir(get_env_w(L"TMP"));

    std::wstring start_user = get_known_folder_w(FOLDERID_Programs);
    std::wstring start_common = get_known_folder_w(FOLDERID_CommonPrograms);
    std::wstring desktop_user = get_known_folder_w(FOLDERID_Desktop);
    std::wstring desktop_common = get_known_folder_w(FOLDERID_PublicDesktop);
    add_dir(start_user);
    add_dir(start_common);
    add_dir(desktop_user);
    add_dir(desktop_common);
    if (!start_user.empty()) {
        add_dir(std::filesystem::path(start_user).parent_path().wstring());
    }
    if (!start_common.empty()) {
        add_dir(std::filesystem::path(start_common).parent_path().wstring());
    }

    std::sort(roots.begin(), roots.end());
    roots.erase(std::unique(roots.begin(), roots.end()), roots.end());
    return roots;
}

bool contains_case_insensitive(const std::wstring& haystack, const std::wstring& needle) {
    if (needle.empty()) {
        return false;
    }
    return to_lower_w(haystack).find(to_lower_w(needle)) != std::wstring::npos;
}

bool split_command_and_args(
    const std::wstring& raw_cmd,
    std::wstring& out_exe,
    std::wstring& out_args
) {
    out_exe.clear();
    out_args.clear();

    std::wstring cmd = trim_w(raw_cmd);
    if (cmd.empty()) {
        return false;
    }

    // Strip wrapping env vars where safe
    WCHAR expanded[2048] = {0};
    DWORD exp_len = ExpandEnvironmentStringsW(cmd.c_str(), expanded, 2048);
    if (exp_len > 0 && exp_len < 2048) {
        cmd = trim_w(expanded);
    }

    if (cmd.front() == L'"') {
        size_t close_quote = cmd.find(L'"', 1);
        if (close_quote == std::wstring::npos) {
            return false;
        }
        out_exe = trim_w(cmd.substr(1, close_quote - 1));
        out_args = trim_w(cmd.substr(close_quote + 1));
        return !out_exe.empty();
    }

    // Handle bare "msiexec ..." cleanly
    std::wstring lower_cmd = to_lower_w(cmd);
    if (lower_cmd.rfind(L"msiexec.exe", 0) == 0 || lower_cmd.rfind(L"msiexec ", 0) == 0 || lower_cmd == L"msiexec") {
        WCHAR sys_dir[MAX_PATH] = {0};
        if (GetSystemDirectoryW(sys_dir, MAX_PATH) > 0) {
            out_exe = (std::filesystem::path(sys_dir) / L"msiexec.exe").wstring();
        } else {
            out_exe = L"msiexec.exe";
        }
        size_t sp = cmd.find_first_of(L" \t");
        if (sp != std::wstring::npos) {
            out_args = trim_w(cmd.substr(sp + 1));
        }
        return true;
    }

    // Unquoted command line: probe longest executable token ending at space or .exe boundary
    for (size_t pos = 0; pos <= cmd.size(); ++pos) {
        if (pos == cmd.size() || cmd[pos] == L' ' || cmd[pos] == L'\t') {
            std::wstring candidate = trim_w(cmd.substr(0, pos));
            std::wstring lower_cand = to_lower_w(candidate);
            bool looks_exec = (lower_cand.size() >= 4 &&
                (lower_cand.rfind(L".exe") == lower_cand.size() - 4 ||
                 lower_cand.rfind(L".bat") == lower_cand.size() - 4 ||
                 lower_cand.rfind(L".cmd") == lower_cand.size() - 4 ||
                 lower_cand.rfind(L".msi") == lower_cand.size() - 4));
            if (looks_exec || pos == cmd.size()) {
                DWORD attrs = GetFileAttributesW(candidate.c_str());
                if (attrs != INVALID_FILE_ATTRIBUTES && !(attrs & FILE_ATTRIBUTE_DIRECTORY)) {
                    out_exe = candidate;
                    if (pos < cmd.size()) {
                        out_args = trim_w(cmd.substr(pos + 1));
                    }
                    return true;
                }
            }
        }
    }

    // Fallback split at first whitespace (for SearchPath / bare binary name)
    size_t sp = cmd.find_first_of(L" \t");
    if (sp == std::wstring::npos) {
        out_exe = cmd;
    } else {
        out_exe = cmd.substr(0, sp);
        out_args = trim_w(cmd.substr(sp + 1));
    }
    return !out_exe.empty();
}

bool is_generic_runner_exe(const std::wstring& exe_path) {
    std::wstring fname = to_lower_w(std::filesystem::path(exe_path).filename().wstring());
    return fname == L"msiexec.exe" || fname == L"msiexec" ||
           fname == L"rundll32.exe" || fname == L"regsvr32.exe" ||
           fname == L"cmd.exe" || fname == L"powershell.exe" ||
           fname == L"pwsh.exe" || fname == L"wscript.exe" ||
           fname == L"cscript.exe";
}

std::wstring sanitize_icon_path(const std::wstring& raw_icon) {
    std::wstring s = strip_quotes_w(raw_icon);
    size_t comma = s.rfind(L',');
    if (comma != std::wstring::npos && comma + 1 < s.size()) {
        bool digits = true;
        for (size_t i = comma + 1; i < s.size(); ++i) {
            wchar_t c = s[i];
            if (!std::iswdigit(c) && c != L'-' && !std::iswspace(c)) {
                digits = false;
                break;
            }
        }
        if (digits) {
            s = trim_w(s.substr(0, comma));
        }
    }
    return strip_quotes_w(s);
}

std::wstring find_safe_install_location(
    const std::wstring& reg_install_loc,
    const std::wstring& uninstall_str,
    const std::wstring& display_icon,
    const std::wstring& display_name,
    const std::wstring& publisher
) {
    auto accept_dir = [](const std::filesystem::path& dir) -> std::wstring {
        if (dir.empty()) {
            return {};
        }
        std::error_code ec;
        if (!std::filesystem::exists(dir, ec) || !std::filesystem::is_directory(dir, ec)) {
            return {};
        }
        if (safety::is_symlink_or_reparse_point(dir)) {
            return {};
        }
        if (!safety::is_safe_cleanup_root(dir) || !is_safe_app_directory(dir)) {
            return {};
        }
        auto canon = std::filesystem::weakly_canonical(dir, ec);
        return ec ? dir.lexically_normal().wstring() : canon.wstring();
    };

    // 1. Registry InstallLocation
    if (!reg_install_loc.empty()) {
        std::wstring expanded = strip_quotes_w(reg_install_loc);
        WCHAR buf[1024] = {0};
        DWORD len = ExpandEnvironmentStringsW(expanded.c_str(), buf, 1024);
        if (len > 0 && len < 1024) {
            expanded = buf;
        }
        std::wstring ok = accept_dir(std::filesystem::path(expanded));
        if (!ok.empty()) {
            return ok;
        }
    }

    // 2. Infer from UninstallString executable parent folder (skipping generic system runners)
    if (!uninstall_str.empty() && !contains_case_insensitive(uninstall_str, L"--uninstall-app-id=")) {
        std::wstring exe, args;
        if (split_command_and_args(uninstall_str, exe, args) && !is_generic_runner_exe(exe)) {
            std::filesystem::path exe_path(exe);
            if (!exe_path.is_absolute()) {
                WCHAR found[MAX_PATH] = {0};
                if (SearchPathW(nullptr, exe.c_str(), L".exe", MAX_PATH, found, nullptr) > 0) {
                    exe_path = found;
                }
            }
            if (exe_path.is_absolute()) {
                std::wstring ok = accept_dir(exe_path.parent_path());
                if (!ok.empty()) {
                    return ok;
                }
            }
        }
    }

    // 3. Infer from DisplayIcon executable parent folder
    if (!display_icon.empty()) {
        std::wstring icon = sanitize_icon_path(display_icon);
        if (!icon.empty()) {
            WCHAR buf[1024] = {0};
            DWORD len = ExpandEnvironmentStringsW(icon.c_str(), buf, 1024);
            if (len > 0 && len < 1024) {
                icon = buf;
            }
            std::filesystem::path icon_path(icon);
            if (icon_path.is_absolute() && !is_generic_runner_exe(icon)) {
                std::wstring ok = accept_dir(icon_path.parent_path());
                if (!ok.empty()) {
                    return ok;
                }
            }
        }
    }

    // 4. Infer from standard install base folders matching DisplayName or Publisher\DisplayName
    if (display_name.size() >= 3) {
        std::vector<std::wstring> bases;
        auto push_env_base = [&](const wchar_t* env_name, const wchar_t* sub = nullptr) {
            std::wstring v = get_env_w(env_name);
            if (!v.empty()) {
                std::filesystem::path p(v);
                if (sub) p /= sub;
                bases.push_back(p.wstring());
            }
        };
        push_env_base(L"ProgramFiles");
        push_env_base(L"ProgramFiles(x86)");
        push_env_base(L"LOCALAPPDATA", L"Programs");

        for (const auto& base_str : bases) {
            std::filesystem::path base(base_str);
            std::wstring direct = accept_dir(base / display_name);
            if (!direct.empty()) {
                return direct;
            }
            if (publisher.size() >= 3) {
                std::wstring pub_app = accept_dir(base / publisher / display_name);
                if (!pub_app.empty()) {
                    return pub_app;
                }
            }
        }
    }

    return {};
}

uint64_t calculate_dir_size_bounded(const std::filesystem::path& root, uint32_t max_depth) {
    uint64_t total = 0;
    std::error_code ec;
    auto iter = std::filesystem::recursive_directory_iterator(
        root,
        std::filesystem::directory_options::skip_permission_denied,
        ec
    );
    if (ec) {
        return 0;
    }
    for (auto it = iter; it != std::filesystem::recursive_directory_iterator(); it.increment(ec)) {
        if (ec) {
            continue;
        }
        if (safety::is_symlink_or_reparse_point(it->path())) {
            it.disable_recursion_pending();
            continue;
        }
        if (it.depth() >= static_cast<int>(max_depth)) {
            it.disable_recursion_pending();
        }
        if (it->is_regular_file(ec)) {
            total += it->file_size(ec);
        }
    }
    return total;
}

jc_app_installer_type_t detect_installer_type(
    bool is_msi,
    const std::wstring& uninstall_str,
    const std::wstring& quiet_str,
    const std::wstring& subkey_name
) {
    if (is_msi || contains_case_insensitive(uninstall_str, L"msiexec")) {
        return JC_INSTALLER_MSI;
    }
    if (contains_case_insensitive(uninstall_str, L"unins0") ||
        contains_case_insensitive(quiet_str, L"/verysilent")) {
        return JC_INSTALLER_INNO;
    }
    if (contains_case_insensitive(uninstall_str, L"uninst.exe") ||
        contains_case_insensitive(quiet_str, L"/S") ||
        contains_case_insensitive(subkey_name, L"NSIS")) {
        return JC_INSTALLER_NSIS;
    }
    return JC_INSTALLER_WIN32;
}

std::wstring extract_guid_from_string(const std::wstring& s) {
    size_t open = s.find(L'{');
    while (open != std::wstring::npos) {
        size_t close = s.find(L'}', open + 1);
        if (close != std::wstring::npos && close - open == 37) {
            std::wstring cand = s.substr(open, 38);
            if (cand[9] == L'-' && cand[14] == L'-' && cand[19] == L'-' && cand[24] == L'-') {
                return cand;
            }
        }
        open = s.find(L'{', open + 1);
    }
    return {};
}

std::wstring expand_env_string_w(const std::wstring& input) {
    if (input.empty()) {
        return {};
    }
    WCHAR buf[2048] = {0};
    DWORD len = ExpandEnvironmentStringsW(input.c_str(), buf, 2048);
    if (len > 0 && len < 2048) {
        return trim_w(buf);
    }
    return trim_w(input);
}

bool file_exists_non_dir(const std::wstring& path) {
    if (path.empty()) {
        return false;
    }
    DWORD attrs = GetFileAttributesW(path.c_str());
    return attrs != INVALID_FILE_ATTRIBUTES && !(attrs & FILE_ATTRIBUTE_DIRECTORY);
}

bool parse_icon_spec(const std::wstring& raw_spec, std::wstring& out_path, int& out_index) {
    out_path.clear();
    out_index = 0;
    std::wstring s = trim_w(raw_spec);
    if (s.empty()) {
        return false;
    }
    size_t comma = s.rfind(L',');
    bool has_index = false;
    if (comma != std::wstring::npos && comma + 1 < s.size()) {
        std::wstring tail = trim_w(s.substr(comma + 1));
        if (!tail.empty()) {
            bool all_int = true;
            for (size_t i = 0; i < tail.size(); ++i) {
                if (i == 0 && tail[i] == L'-' && tail.size() > 1) continue;
                if (!std::iswdigit(tail[i])) {
                    all_int = false;
                    break;
                }
            }
            if (all_int) {
                try {
                    out_index = std::stoi(wide_to_utf8(tail));
                    s = trim_w(s.substr(0, comma));
                    has_index = true;
                } catch (...) {
                    out_index = 0;
                }
            }
        }
    }
    (void)has_index;
    out_path = expand_env_string_w(strip_quotes_w(s));
    return !out_path.empty();
}

std::wstring resolve_icon_source(
    const std::wstring& display_icon,
    const std::wstring& install_location,
    const std::wstring& uninstall_string,
    const std::wstring& display_name,
    const std::wstring& subkey_name,
    bool is_windows_installer
) {
    // 1. Registry DisplayIcon (Geek FindIconFromDisplayIcon)
    if (!display_icon.empty()) {
        std::wstring path;
        int idx = 0;
        if (parse_icon_spec(display_icon, path, idx) && file_exists_non_dir(path)) {
            if (idx != 0) {
                return path + L"," + std::to_wstring(idx);
            }
            return path;
        }
    }

    // 2. MSI %WINDIR%\Installer\{ProductCode} cache (Geek FindBestIconForWindowsInstaller)
    if (is_windows_installer && subkey_name.size() >= 38 &&
        subkey_name.front() == L'{' && subkey_name.back() == L'}') {
        WCHAR win_dir[MAX_PATH] = {0};
        if (GetWindowsDirectoryW(win_dir, MAX_PATH) > 0) {
            std::filesystem::path msi_dir = std::filesystem::path(win_dir) / L"Installer" / subkey_name;
            std::error_code ec;
            if (std::filesystem::exists(msi_dir, ec) && std::filesystem::is_directory(msi_dir, ec)) {
                std::wstring fallback_exe;
                for (const auto& entry : std::filesystem::directory_iterator(
                         msi_dir, std::filesystem::directory_options::skip_permission_denied, ec)) {
                    if (ec || !entry.is_regular_file(ec)) continue;
                    std::wstring ext = to_lower_w(entry.path().extension().wstring());
                    if (ext == L".ico") {
                        return entry.path().wstring();
                    }
                    if (ext == L".exe" && fallback_exe.empty()) {
                        fallback_exe = entry.path().wstring();
                    }
                }
                if (!fallback_exe.empty()) {
                    return fallback_exe;
                }
            }
        }
    }

    // 3. Top-level main executable in validated InstallLocation (Geek FindIconInInstallLocation)
    if (!install_location.empty()) {
        std::error_code ec;
        std::filesystem::path idir(install_location);
        if (std::filesystem::exists(idir, ec) && std::filesystem::is_directory(idir, ec)) {
            std::wstring lower_name = to_lower_w(display_name);
            std::wstring best_exe;
            uint64_t best_size = 0;
            for (const auto& entry : std::filesystem::directory_iterator(
                     idir, std::filesystem::directory_options::skip_permission_denied, ec)) {
                if (ec || !entry.is_regular_file(ec)) continue;
                std::wstring fname = to_lower_w(entry.path().filename().wstring());
                std::wstring ext = to_lower_w(entry.path().extension().wstring());
                if (ext == L".ico" && fname.find(L"uninst") == std::wstring::npos) {
                    return entry.path().wstring();
                }
                if (ext != L".exe") continue;
                if (fname.find(L"uninst") != std::wstring::npos ||
                    fname.find(L"unins0") != std::wstring::npos ||
                    fname.find(L"setup") != std::wstring::npos) {
                    continue;
                }
                std::wstring stem = to_lower_w(entry.path().stem().wstring());
                if (lower_name.size() >= 4 && stem.size() >= 3 &&
                    lower_name.find(stem) != std::wstring::npos) {
                    return entry.path().wstring();
                }
                uint64_t sz = entry.file_size(ec);
                if (!ec && sz >= best_size) {
                    best_size = sz;
                    best_exe = entry.path().wstring();
                }
            }
            if (!best_exe.empty()) {
                return best_exe;
            }
        }
    }

    // 4. UninstallString executable (skipping generic system runners)
    if (!uninstall_string.empty()) {
        std::wstring exe, args;
        if (split_command_and_args(uninstall_string, exe, args) &&
            !is_generic_runner_exe(exe) && file_exists_non_dir(exe)) {
            return exe;
        }
    }

    return {};
}

std::wstring read_reg_string(HKEY key, const wchar_t* value_name) {
    DWORD type = 0;
    DWORD byte_len = 0;
    if (RegQueryValueExW(key, value_name, nullptr, &type, nullptr, &byte_len) != ERROR_SUCCESS) {
        return {};
    }
    if ((type != REG_SZ && type != REG_EXPAND_SZ) || byte_len == 0) {
        return {};
    }
    std::vector<wchar_t> buf((byte_len / sizeof(wchar_t)) + 2, L'\0');
    DWORD read_bytes = byte_len;
    if (RegQueryValueExW(
            key, value_name, nullptr, &type,
            reinterpret_cast<LPBYTE>(buf.data()), &read_bytes
        ) != ERROR_SUCCESS) {
        return {};
    }
    buf.back() = L'\0';
    std::wstring val(buf.data());
    if (type == REG_EXPAND_SZ && !val.empty()) {
        DWORD needed = ExpandEnvironmentStringsW(val.c_str(), nullptr, 0);
        if (needed > 1 && needed < 4096) {
            std::wstring exp(needed, L'\0');
            if (ExpandEnvironmentStringsW(val.c_str(), exp.data(), needed) > 0) {
                exp.resize(needed - 1);
                return trim_w(exp);
            }
        }
    }
    return trim_w(val);
}

bool read_reg_dword(HKEY key, const wchar_t* value_name, DWORD& out_val) {
    DWORD type = 0;
    DWORD byte_len = sizeof(DWORD);
    DWORD val = 0;
    if (RegQueryValueExW(
            key, value_name, nullptr, &type,
            reinterpret_cast<LPBYTE>(&val), &byte_len
        ) != ERROR_SUCCESS || type != REG_DWORD) {
        return false;
    }
    out_val = val;
    return true;
}

bool is_guid_subkey(const std::wstring& name) {
    return name.size() >= 38 && name.front() == L'{' && name.back() == L'}';
}

void enumerate_registry_hive(
    HKEY root_key,
    const wchar_t* base_subkey,
    REGSAM wow64_flag,
    jc_app_hive_t hive_enum,
    const wchar_t* hive_prefix,
    bool include_system_components,
    bool calculate_missing_sizes,
    std::vector<AppRecord>& out_records
) {
    HKEY h_parent = nullptr;
    const REGSAM access = KEY_READ | wow64_flag;
    if (RegOpenKeyExW(root_key, base_subkey, 0, access, &h_parent) != ERROR_SUCCESS) {
        return;
    }

    DWORD subkey_count = 0;
    DWORD max_subkey_len = 0;
    if (RegQueryInfoKeyW(
            h_parent, nullptr, nullptr, nullptr, &subkey_count,
            &max_subkey_len, nullptr, nullptr, nullptr, nullptr, nullptr, nullptr
        ) == ERROR_SUCCESS) {
        std::vector<wchar_t> name_buf(max_subkey_len + 4, L'\0');
        for (DWORD idx = 0; idx < subkey_count; ++idx) {
            DWORD name_len = max_subkey_len + 2;
            if (RegEnumKeyExW(
                    h_parent, idx, name_buf.data(), &name_len,
                    nullptr, nullptr, nullptr, nullptr
                ) != ERROR_SUCCESS) {
                continue;
            }
            std::wstring subkey(name_buf.data(), name_len);

            HKEY h_app = nullptr;
            if (RegOpenKeyExW(h_parent, subkey.c_str(), 0, access, &h_app) != ERROR_SUCCESS) {
                continue;
            }

            AppRecord rec;
            rec.subkey_name = subkey;
            rec.app_id = std::wstring(hive_prefix) + L"\\" + subkey;
            rec.registry_key_path = std::wstring(base_subkey) + L"\\" + subkey;
            rec.hive = hive_enum;
            if (hive_enum == JC_HIVE_HKLM_64) rec.reg_hive = JC_REG_HIVE_HKLM_64;
            else if (hive_enum == JC_HIVE_HKLM_32) rec.reg_hive = JC_REG_HIVE_HKLM_32;
            else if (hive_enum == JC_HIVE_HKCU) {
                rec.reg_hive = (wow64_flag == KEY_WOW64_32KEY)
                    ? JC_REG_HIVE_HKCU_32 : JC_REG_HIVE_HKCU_64;
            }
            rec.display_name = read_reg_string(h_app, L"DisplayName");
            if (!rec.display_name.empty()) {
                DWORD sys_comp = 0;
                if (read_reg_dword(h_app, L"SystemComponent", sys_comp) && sys_comp == 1) {
                    rec.is_system_component = true;
                }
                std::wstring parent_key = read_reg_string(h_app, L"ParentKeyName");
                std::wstring release_type = to_lower_w(read_reg_string(h_app, L"ReleaseType"));
                if (!parent_key.empty() ||
                    release_type == L"update" ||
                    release_type == L"hotfix" ||
                    release_type == L"security update") {
                    rec.is_update = true;
                }

                DWORD msi_flag = 0;
                if (read_reg_dword(h_app, L"WindowsInstaller", msi_flag) && msi_flag == 1) {
                    rec.is_windows_installer = true;
                }

                rec.uninstall_string = read_reg_string(h_app, L"UninstallString");
                rec.quiet_uninstall_string = read_reg_string(h_app, L"QuietUninstallString");
                if (is_guid_subkey(subkey)) {
                    rec.product_code = subkey;
                } else {
                    rec.product_code = extract_guid_from_string(rec.uninstall_string);
                }
                if (rec.is_windows_installer && rec.uninstall_string.empty() && !rec.product_code.empty()) {
                    rec.uninstall_string = L"msiexec.exe /X" + rec.product_code;
                }
                rec.can_uninstall = (!rec.uninstall_string.empty() || !rec.quiet_uninstall_string.empty());

                const bool skip = !include_system_components && (rec.is_system_component || rec.is_update);
                if (!skip) {
                    rec.publisher = read_reg_string(h_app, L"Publisher");
                    rec.display_version = read_reg_string(h_app, L"DisplayVersion");
                    rec.install_date = read_reg_string(h_app, L"InstallDate");
                    rec.display_icon = read_reg_string(h_app, L"DisplayIcon");

                    std::wstring raw_loc = read_reg_string(h_app, L"InstallLocation");
                    rec.install_location = find_safe_install_location(
                        raw_loc,
                        rec.uninstall_string,
                        rec.display_icon,
                        rec.display_name,
                        rec.publisher
                    );

                    DWORD size_kb = 0;
                    if (read_reg_dword(h_app, L"EstimatedSize", size_kb)) {
                        rec.estimated_size_bytes = static_cast<uint64_t>(size_kb) * 1024ULL;
                    } else if (calculate_missing_sizes && !rec.install_location.empty()) {
                        rec.estimated_size_bytes = calculate_dir_size_bounded(rec.install_location);
                    }

                    rec.installer_type = detect_installer_type(
                        rec.is_windows_installer,
                        rec.uninstall_string,
                        rec.quiet_uninstall_string,
                        subkey
                    );
                    rec.resolved_icon_source = resolve_icon_source(
                        rec.display_icon,
                        rec.install_location,
                        rec.uninstall_string,
                        rec.display_name,
                        subkey,
                        rec.is_windows_installer
                    );
                    out_records.push_back(std::move(rec));
                }
            }
            RegCloseKey(h_app);
        }
    }

    RegCloseKey(h_parent);
}

void enumerate_test_fixtures(
    const std::filesystem::path& fixture_dir,
    bool include_system_components,
    bool calculate_missing_sizes,
    std::vector<AppRecord>& out_records
) {
    std::error_code ec;
    if (!std::filesystem::exists(fixture_dir, ec) || !std::filesystem::is_directory(fixture_dir, ec)) {
        return;
    }

    for (const auto& entry : std::filesystem::directory_iterator(fixture_dir, ec)) {
        if (ec || !entry.is_regular_file(ec)) {
            continue;
        }
        if (entry.path().extension() != ".app" && entry.path().extension() != ".ini") {
            continue;
        }
        std::ifstream in(entry.path());
        if (!in.is_open()) {
            continue;
        }
        AppRecord rec;
        rec.subkey_name = entry.path().stem().wstring();
        rec.hive = JC_HIVE_HKLM_64;
        std::string line;
        uint64_t size_kb = 0;
        while (std::getline(in, line)) {
            if (!line.empty() && line.back() == '\r') {
                line.pop_back();
            }
            size_t eq = line.find('=');
            if (eq == std::string::npos) {
                continue;
            }
            std::string k = line.substr(0, eq);
            std::wstring v = trim_w(utf8_to_wide(line.substr(eq + 1).c_str()));
            if (k == "AppId") rec.app_id = v;
            else if (k == "DisplayName") rec.display_name = v;
            else if (k == "Publisher") rec.publisher = v;
            else if (k == "DisplayVersion") rec.display_version = v;
            else if (k == "InstallDate") rec.install_date = v;
            else if (k == "InstallLocation") rec.install_location = v;
            else if (k == "DisplayIcon") rec.display_icon = v;
            else if (k == "UninstallString") rec.uninstall_string = v;
            else if (k == "QuietUninstallString") rec.quiet_uninstall_string = v;
            else if (k == "Subkey") rec.subkey_name = v;
            else if (k == "Hive") {
                if (v == L"HKLM32") rec.hive = JC_HIVE_HKLM_32;
                else if (v == L"HKCU") rec.hive = JC_HIVE_HKCU;
                else rec.hive = JC_HIVE_HKLM_64;
            }
            else if (k == "SystemComponent") rec.is_system_component = (v == L"1");
            else if (k == "WindowsInstaller") rec.is_windows_installer = (v == L"1");
            else if (k == "ReleaseType") {
                std::wstring lv = to_lower_w(v);
                rec.is_update = (lv == L"update" || lv == L"hotfix" || lv == L"security update");
            }
            else if (k == "EstimatedSizeKB") {
                try { size_kb = std::stoull(wide_to_utf8(v)); } catch (...) {}
            }
        }
        if (rec.display_name.empty()) {
            continue;
        }
        if (rec.app_id.empty()) {
            rec.app_id = L"TEST\\" + rec.subkey_name;
        }
        if (rec.is_windows_installer && rec.uninstall_string.empty() && is_guid_subkey(rec.subkey_name)) {
            rec.uninstall_string = L"msiexec.exe /X" + rec.subkey_name;
        }
        if (is_guid_subkey(rec.subkey_name)) {
            rec.product_code = rec.subkey_name;
        } else {
            rec.product_code = extract_guid_from_string(rec.uninstall_string);
        }
        rec.can_uninstall = (!rec.uninstall_string.empty() || !rec.quiet_uninstall_string.empty());
        const bool skip = !include_system_components && (rec.is_system_component || rec.is_update);
        if (skip) {
            continue;
        }
        rec.install_location = find_safe_install_location(
            rec.install_location,
            rec.uninstall_string,
            rec.display_icon,
            rec.display_name,
            rec.publisher
        );
        if (size_kb > 0) {
            rec.estimated_size_bytes = size_kb * 1024ULL;
        } else if (calculate_missing_sizes && !rec.install_location.empty()) {
            rec.estimated_size_bytes = calculate_dir_size_bounded(rec.install_location);
        }
        rec.installer_type = detect_installer_type(
            rec.is_windows_installer,
            rec.uninstall_string,
            rec.quiet_uninstall_string,
            rec.subkey_name
        );
        rec.resolved_icon_source = resolve_icon_source(
            rec.display_icon,
            rec.install_location,
            rec.uninstall_string,
            rec.display_name,
            rec.subkey_name,
            rec.is_windows_installer
        );
        out_records.push_back(std::move(rec));
    }
}

void deduplicate_and_sort(std::vector<AppRecord>& records) {
    // Geek WhichItemBetter logic: merge MSI GUID matches (Uninstall <-> Installer\UserData),
    // Store packages by PackageFullName, and Win32 items only when version/uninstaller match
    // so side-by-side versions or distinct editions are never dropped.
    std::map<std::wstring, AppRecord> best;
    for (auto& rec : records) {
        std::wstring key;
        if (!rec.product_code.empty()) {
            key = L"MSI|" + to_lower_w(rec.product_code);
        } else if (rec.is_store_app && !rec.package_full_name.empty()) {
            key = L"APPX|" + to_lower_w(rec.package_full_name);
        } else {
            key = L"WIN32|" + to_lower_w(rec.display_name) + L"|" +
                  to_lower_w(rec.publisher) + L"|" +
                  to_lower_w(rec.display_version) + L"|" +
                  to_lower_w(trim_w(rec.uninstall_string));
        }
        auto it = best.find(key);
        if (it == best.end()) {
            best.emplace(key, std::move(rec));
        } else {
            AppRecord& cur = it->second;
            if (rec.quality_score() > cur.quality_score()) {
                if (rec.install_location.empty() && !cur.install_location.empty()) {
                    rec.install_location = cur.install_location;
                }
                if (rec.estimated_size_bytes == 0 && cur.estimated_size_bytes > 0) {
                    rec.estimated_size_bytes = cur.estimated_size_bytes;
                }
                if (rec.resolved_icon_source.empty() && !cur.resolved_icon_source.empty()) {
                    rec.resolved_icon_source = cur.resolved_icon_source;
                }
                if (rec.registry_key_path.empty() && !cur.registry_key_path.empty()) {
                    rec.registry_key_path = cur.registry_key_path;
                }
                cur = std::move(rec);
            } else {
                if (cur.install_location.empty() && !rec.install_location.empty()) {
                    cur.install_location = rec.install_location;
                }
                if (cur.estimated_size_bytes == 0 && rec.estimated_size_bytes > 0) {
                    cur.estimated_size_bytes = rec.estimated_size_bytes;
                }
                if (cur.resolved_icon_source.empty() && !rec.resolved_icon_source.empty()) {
                    cur.resolved_icon_source = rec.resolved_icon_source;
                }
                if (cur.registry_key_path.empty() && !rec.registry_key_path.empty()) {
                    cur.registry_key_path = rec.registry_key_path;
                }
            }
        }
    }

    records.clear();
    records.reserve(best.size());
    for (auto& kv : best) {
        records.push_back(std::move(kv.second));
    }
    std::sort(records.begin(), records.end(), [](const AppRecord& a, const AppRecord& b) {
        return to_lower_w(a.display_name) < to_lower_w(b.display_name);
    });
}

bool is_generic_name_token(const std::wstring& lower_token) {
    if (lower_token.size() < 4) {
        return true;
    }
    static const wchar_t* kGeneric[] = {
        L"microsoft", L"windows", L"program", L"programs", L"common", L"system",
        L"default", L"users", L"user", L"appdata", L"local", L"roaming",
        L"programdata", L"software", L"installer", L"setup", L"update",
        L"updates", L"application", L"applications", L"corporation", L"inc.",
        L"ltd.", L"llc", L"gmbh", L"technologies", L"solutions"
    };
    for (const wchar_t* g : kGeneric) {
        if (lower_token == g) {
            return true;
        }
    }
    return false;
}

bool name_matches_app_folder(
    const std::wstring& dir_name,
    const std::wstring& app_name,
    const std::wstring& publisher
) {
    std::wstring d = to_lower_w(trim_w(dir_name));
    std::wstring a = to_lower_w(trim_w(app_name));
    if (d.empty() || is_generic_name_token(d)) {
        return false;
    }
    if (!a.empty() && !is_generic_name_token(a)) {
        if (d == a) {
            return true;
        }
        // Prefix or whole-word substring match only for sufficiently specific app names (>= 5 chars)
        if (a.size() >= 5 && d.find(a) != std::wstring::npos) {
            return true;
        }
    }
    std::wstring p = to_lower_w(trim_w(publisher));
    if (!p.empty() && p.size() >= 5 && !is_generic_name_token(p) && d == p) {
        return true;
    }
    return false;
}

std::wstring resolve_lnk_target(const std::filesystem::path& lnk_path) {
    IShellLinkW* psl = nullptr;
    if (FAILED(CoCreateInstance(CLSID_ShellLink, nullptr, CLSCTX_INPROC_SERVER,
                                IID_IShellLinkW, reinterpret_cast<void**>(&psl))) || !psl) {
        return {};
    }
    std::wstring target;
    IPersistFile* ppf = nullptr;
    if (SUCCEEDED(psl->QueryInterface(IID_IPersistFile, reinterpret_cast<void**>(&ppf))) && ppf) {
        if (SUCCEEDED(ppf->Load(lnk_path.c_str(), STGM_READ))) {
            WCHAR sz_path[MAX_PATH] = {0};
            if (SUCCEEDED(psl->GetPath(sz_path, MAX_PATH, nullptr, SLGP_RAWPATH))) {
                target = sz_path;
            }
        }
        ppf->Release();
    }
    psl->Release();
    return target;
}

void collect_files_in_approved_dir(
    const std::filesystem::path& dir_root,
    uint32_t category,
    uint32_t max_depth,
    const volatile int32_t* cancel_token,
    std::vector<jc_leftover_item_t>& out_items,
    std::set<std::wstring>& seen_paths,
    uint64_t& out_total_bytes,
    bool& out_cancelled
) {
    if (!safety::is_safe_cleanup_root(dir_root) || !is_safe_app_directory(dir_root)) {
        return;
    }
    std::error_code ec;
    if (!std::filesystem::exists(dir_root, ec) || !std::filesystem::is_directory(dir_root, ec)) {
        return;
    }
    if (safety::is_symlink_or_reparse_point(dir_root)) {
        return;
    }

    auto norm_root = std::filesystem::weakly_canonical(dir_root, ec);
    if (ec) {
        return;
    }

    auto iter = std::filesystem::recursive_directory_iterator(
        norm_root,
        std::filesystem::directory_options::skip_permission_denied,
        ec
    );
    if (ec) {
        return;
    }

    for (auto it = iter; it != std::filesystem::recursive_directory_iterator(); it.increment(ec)) {
        if (cancel_token && *cancel_token != 0) {
            out_cancelled = true;
            return;
        }
        if (ec) {
            continue;
        }
        const auto& p = it->path();
        if (safety::is_symlink_or_reparse_point(p)) {
            it.disable_recursion_pending();
            continue;
        }
        if (!safety::is_contained_within_root(p, norm_root)) {
            it.disable_recursion_pending();
            continue;
        }
        if (it.depth() >= static_cast<int>(max_depth)) {
            it.disable_recursion_pending();
        }
        if (it->is_regular_file(ec)) {
            std::wstring key = normalize_path_key(p);
            if (!seen_paths.insert(key).second) {
                continue;
            }
            uint64_t sz = it->file_size(ec);
            if (ec) sz = 0;

            jc_leftover_item_t item{};
            copy_wide_to_utf8_buf(item.full_path, p.wstring());
            copy_wide_to_utf8_buf(item.approved_root, norm_root.wstring());
            item.size_bytes = sz;
            item.category = category;
            item.is_locked = safety::is_file_locked(p) ? 1U : 0U;
            out_items.push_back(item);
            out_total_bytes += sz;
        }
    }
}

void scan_appdata_base(
    const std::filesystem::path& base_dir,
    uint32_t category,
    const std::wstring& app_name,
    const std::wstring& publisher,
    uint32_t max_depth,
    const volatile int32_t* cancel_token,
    std::vector<jc_leftover_item_t>& out_items,
    std::set<std::wstring>& seen_paths,
    uint64_t& out_total_bytes,
    bool& out_cancelled
) {
    std::error_code ec;
    if (!std::filesystem::exists(base_dir, ec) || !std::filesystem::is_directory(base_dir, ec)) {
        return;
    }
    if (safety::is_symlink_or_reparse_point(base_dir)) {
        return;
    }

    for (const auto& entry : std::filesystem::directory_iterator(
             base_dir, std::filesystem::directory_options::skip_permission_denied, ec)) {
        if (cancel_token && *cancel_token != 0) {
            out_cancelled = true;
            return;
        }
        if (ec || !entry.is_directory(ec) || safety::is_symlink_or_reparse_point(entry.path())) {
            continue;
        }
        std::wstring dname = entry.path().filename().wstring();
        if (name_matches_app_folder(dname, app_name, L"")) {
            collect_files_in_approved_dir(
                entry.path(), category, max_depth, cancel_token,
                out_items, seen_paths, out_total_bytes, out_cancelled
            );
        } else if (!publisher.empty() && !is_generic_name_token(to_lower_w(publisher)) &&
                   to_lower_w(dname) == to_lower_w(trim_w(publisher))) {
            // Check <Publisher>\<AppName> inside publisher directory
            std::filesystem::path pub_sub = entry.path() / trim_w(app_name);
            if (std::filesystem::exists(pub_sub, ec) && std::filesystem::is_directory(pub_sub, ec)) {
                collect_files_in_approved_dir(
                    pub_sub, category, max_depth, cancel_token,
                    out_items, seen_paths, out_total_bytes, out_cancelled
                );
            }
        }
        if (out_cancelled) {
            return;
        }
    }
}

void scan_shortcuts_dir(
    const std::filesystem::path& sc_root,
    const std::wstring& app_name,
    const std::wstring& norm_install_loc,
    uint32_t max_depth,
    const volatile int32_t* cancel_token,
    std::vector<jc_leftover_item_t>& out_items,
    std::set<std::wstring>& seen_paths,
    uint64_t& out_total_bytes,
    bool& out_cancelled
) {
    std::error_code ec;
    if (!std::filesystem::exists(sc_root, ec) || !std::filesystem::is_directory(sc_root, ec)) {
        return;
    }
    if (safety::is_symlink_or_reparse_point(sc_root)) {
        return;
    }

    auto norm_root = std::filesystem::weakly_canonical(sc_root, ec);
    if (ec) {
        return;
    }

    auto iter = std::filesystem::recursive_directory_iterator(
        norm_root,
        std::filesystem::directory_options::skip_permission_denied,
        ec
    );
    if (ec) {
        return;
    }

    for (auto it = iter; it != std::filesystem::recursive_directory_iterator(); it.increment(ec)) {
        if (cancel_token && *cancel_token != 0) {
            out_cancelled = true;
            return;
        }
        if (ec) continue;
        const auto& p = it->path();
        if (safety::is_symlink_or_reparse_point(p) || !safety::is_contained_within_root(p, norm_root)) {
            it.disable_recursion_pending();
            continue;
        }
        if (it.depth() >= static_cast<int>(max_depth)) {
            it.disable_recursion_pending();
        }
        if (!it->is_regular_file(ec)) {
            continue;
        }
        if (to_lower_w(p.extension().wstring()) != L".lnk") {
            continue;
        }

        bool matched = false;
        std::wstring target = resolve_lnk_target(p);
        if (!target.empty() && !contains_case_insensitive(target, L"msiexec.exe")) {
            if (!norm_install_loc.empty()) {
                std::wstring norm_target = normalize_path_key(std::filesystem::path(target));
                if (norm_target == norm_install_loc ||
                    norm_target.rfind(norm_install_loc + L"\\", 0) == 0) {
                    matched = true;
                }
            }
        }
        if (!matched && app_name.size() >= 5 && !is_generic_name_token(to_lower_w(app_name))) {
            std::wstring stem = p.stem().wstring();
            if (to_lower_w(stem) == to_lower_w(trim_w(app_name))) {
                matched = true;
            }
        }
        if (!matched) {
            continue;
        }

        std::wstring key = normalize_path_key(p);
        if (!seen_paths.insert(key).second) {
            continue;
        }
        uint64_t sz = it->file_size(ec);
        if (ec) sz = 0;

        jc_leftover_item_t item{};
        copy_wide_to_utf8_buf(item.full_path, p.wstring());
        copy_wide_to_utf8_buf(item.approved_root, norm_root.wstring());
        item.size_bytes = sz;
        item.category = JC_LEFTOVER_SHORTCUT;
        item.is_locked = safety::is_file_locked(p) ? 1U : 0U;
        out_items.push_back(item);
        out_total_bytes += sz;
    }
}

std::vector<DWORD> find_child_pids(DWORD parent_pid, const std::wstring& exe_dir_lower) {
    std::vector<DWORD> children;
    HANDLE snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
    if (snap == INVALID_HANDLE_VALUE) {
        return children;
    }

    PROCESSENTRY32W pe{};
    pe.dwSize = sizeof(pe);
    if (Process32FirstW(snap, &pe)) {
        do {
            if (pe.th32ProcessID == 0 || pe.th32ProcessID == parent_pid) {
                continue;
            }
            if (pe.th32ParentProcessID == parent_pid) {
                children.push_back(pe.th32ProcessID);
                continue;
            }
            if (!exe_dir_lower.empty()) {
                HANDLE h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, FALSE, pe.th32ProcessID);
                if (h) {
                    WCHAR path_buf[MAX_PATH] = {0};
                    DWORD sz = MAX_PATH;
                    if (QueryFullProcessImageNameW(h, 0, path_buf, &sz)) {
                        std::wstring lower_img = to_lower_w(path_buf);
                        if (lower_img.rfind(exe_dir_lower, 0) == 0 &&
                            lower_img.find(L"uninst") != std::wstring::npos) {
                            children.push_back(pe.th32ProcessID);
                        }
                    }
                    CloseHandle(h);
                }
            }
        } while (Process32NextW(snap, &pe));
    }
    CloseHandle(snap);
    return children;
}

bool wait_handle_with_cancel(
    HANDLE h_proc,
    const volatile int32_t* cancel_token,
    std::chrono::steady_clock::time_point deadline,
    bool& out_cancelled,
    bool& out_timed_out
) {
    while (true) {
        if (cancel_token && *cancel_token != 0) {
            out_cancelled = true;
            return false;
        }
        if (std::chrono::steady_clock::now() >= deadline) {
            out_timed_out = true;
            return false;
        }
        DWORD wr = WaitForSingleObject(h_proc, 100);
        if (wr == WAIT_OBJECT_0) {
            return true;
        }
        if (wr != WAIT_TIMEOUT) {
            return false;
        }
    }
}

} // namespace win_internal

using namespace win_internal;

bool is_safe_app_directory(const std::filesystem::path& candidate) {
    if (candidate.empty()) {
        return false;
    }
    std::error_code ec;
    auto norm = std::filesystem::weakly_canonical(candidate, ec);
    if (ec) {
        return false;
    }
    if (norm == norm.root_path() || norm.parent_path() == norm) {
        return false;
    }
    if (safety::is_symlink_or_reparse_point(norm)) {
        return false;
    }

    const std::wstring norm_key = normalize_path_key(norm);
    static const std::vector<std::wstring> kForbidden = build_forbidden_install_roots();
    for (const auto& f : kForbidden) {
        if (norm_key == f) {
            return false;
        }
    }

    // Must not sit inside %WINDIR% (never delete OS files)
    WCHAR win_dir[MAX_PATH] = {0};
    if (GetWindowsDirectoryW(win_dir, MAX_PATH) > 0) {
        std::wstring win_key = normalize_path_key(win_dir);
        if (norm_key == win_key || norm_key.rfind(win_key + L"\\", 0) == 0) {
            return false;
        }
    }

    return true;
}

bool is_safe_shortcut_parent(const std::filesystem::path& candidate, bool allow_custom_test_root) {
    if (candidate.empty()) {
        return false;
    }
    std::wstring cand_key = normalize_path_key(candidate);
    std::vector<std::wstring> allowed;
    auto add = [&](const std::wstring& s) {
        if (!s.empty()) allowed.push_back(normalize_path_key(s));
    };
    add(get_known_folder_w(FOLDERID_Programs));
    add(get_known_folder_w(FOLDERID_CommonPrograms));
    add(get_known_folder_w(FOLDERID_Desktop));
    add(get_known_folder_w(FOLDERID_PublicDesktop));

    for (const auto& base : allowed) {
        if (cand_key == base || cand_key.rfind(base + L"\\", 0) == 0) {
            return true;
        }
    }

    if (allow_custom_test_root) {
        return safety::is_safe_cleanup_root(candidate) && is_safe_app_directory(candidate);
    }
    return false;
}

jc_status_t list_installed_apps(
    const jc_app_list_options_t* options,
    std::vector<jc_installed_app_t>& out_apps
) {
    const bool include_sys = options->include_system_components != 0;
    const bool calc_sizes = options->calculate_missing_sizes != 0;
    std::vector<AppRecord> records;

    if (options->test_root_override && options->test_root_override[0] != '\0') {
        std::filesystem::path fixture_dir(utf8_to_wide(options->test_root_override));
        enumerate_test_fixtures(fixture_dir, include_sys, calc_sizes, records);
    } else {
        const wchar_t* kUninstallPath = L"SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Uninstall";
        enumerate_registry_hive(
            HKEY_LOCAL_MACHINE, kUninstallPath, KEY_WOW64_64KEY,
            JC_HIVE_HKLM_64, L"HKLM64", include_sys, calc_sizes, records
        );
        enumerate_registry_hive(
            HKEY_LOCAL_MACHINE, kUninstallPath, KEY_WOW64_32KEY,
            JC_HIVE_HKLM_32, L"HKLM32", include_sys, calc_sizes, records
        );
        enumerate_registry_hive(
            HKEY_CURRENT_USER, kUninstallPath, KEY_WOW64_64KEY,
            JC_HIVE_HKCU, L"HKCU64", include_sys, calc_sizes, records
        );
        enumerate_registry_hive(
            HKEY_CURRENT_USER, kUninstallPath, KEY_WOW64_32KEY,
            JC_HIVE_HKCU, L"HKCU32", include_sys, calc_sizes, records
        );
        win_internal::enumerate_msi_userdata(include_sys, calc_sizes, records);
        win_internal::enumerate_store_apps(include_sys, records);
    }

    deduplicate_and_sort(records);

    out_apps.clear();
    out_apps.reserve(records.size());
    for (const auto& rec : records) {
        jc_installed_app_t app{};
        copy_wide_to_utf8_buf(app.app_id, rec.app_id);
        copy_wide_to_utf8_buf(app.display_name, rec.display_name);
        copy_wide_to_utf8_buf(app.publisher, rec.publisher);
        copy_wide_to_utf8_buf(app.display_version, rec.display_version);
        copy_wide_to_utf8_buf(app.install_date, rec.install_date);
        copy_wide_to_utf8_buf(app.install_location, rec.install_location);
        copy_wide_to_utf8_buf(app.uninstall_string, rec.uninstall_string);
        copy_wide_to_utf8_buf(app.quiet_uninstall_string, rec.quiet_uninstall_string);
        copy_wide_to_utf8_buf(app.icon_source, rec.resolved_icon_source);
        copy_wide_to_utf8_buf(app.registry_key_path, rec.registry_key_path);
        copy_wide_to_utf8_buf(app.product_code, rec.product_code);
        copy_wide_to_utf8_buf(app.package_full_name, rec.package_full_name);
        app.estimated_size_bytes = rec.estimated_size_bytes;
        app.installer_type = static_cast<uint32_t>(rec.installer_type);
        app.hive = static_cast<uint32_t>(rec.hive);
        app.is_windows_installer = rec.is_windows_installer ? 1U : 0U;
        app.has_quiet_uninstall = rec.quiet_uninstall_string.empty() ? 0U : 1U;
        app.can_uninstall = rec.can_uninstall ? 1U : 0U;
        app.is_store_app = rec.is_store_app ? 1U : 0U;
        out_apps.push_back(app);
    }
    return JC_OK;
}

jc_status_t run_app_uninstaller(
    const jc_uninstall_options_t* options,
    jc_uninstall_result_t* out_result
) {
    auto t0 = std::chrono::steady_clock::now();
    out_result->launched = 0;
    out_result->exited = 0;
    out_result->exit_code = -1;
    out_result->timed_out = 0;
    out_result->was_cancelled = 0;
    out_result->child_processes_waited = 0;
    out_result->duration_ms = 0;
    std::memset(out_result->message, 0, sizeof(out_result->message));

    if (options->package_full_name && options->package_full_name[0] != '\0') {
        std::wstring pkg = utf8_to_wide(options->package_full_name);
        return win_internal::remove_store_app_package(
            pkg.c_str(), options->timeout_ms, options->cancel_token, out_result
        );
    }

    std::wstring raw_cmd = utf8_to_wide(options->uninstall_command);
    std::wstring exe_path, args;
    if (!split_command_and_args(raw_cmd, exe_path, args)) {
        copy_wide_to_utf8_buf(out_result->message, L"Invalid or empty uninstall command.");
        return JC_ERROR_INVALID_ARGUMENT;
    }

    // Build direct command line for CreateProcessW without cmd.exe shell invocation
    std::wstring full_cmdline = L"\"" + exe_path + L"\"";
    if (!args.empty()) {
        full_cmdline += L" " + args;
    }
    std::vector<wchar_t> mutable_cmd(full_cmdline.begin(), full_cmdline.end());
    mutable_cmd.push_back(L'\0');

    HANDLE h_job = CreateJobObjectW(nullptr, nullptr);
    STARTUPINFOW si{};
    si.cb = sizeof(si);
    PROCESS_INFORMATION pi{};

    HANDLE proc_handle = nullptr;
    DWORD root_pid = 0;

    BOOL started = CreateProcessW(
        exe_path.c_str(),
        mutable_cmd.data(),
        nullptr,
        nullptr,
        FALSE,
        0,
        nullptr,
        nullptr,
        &si,
        &pi
    );

    if (started) {
        CloseHandle(pi.hThread);
        proc_handle = pi.hProcess;
        root_pid = pi.dwProcessId;
        if (h_job) {
            AssignProcessToJobObject(h_job, proc_handle);
        }
    } else {
        DWORD err = GetLastError();
        if (err == ERROR_ELEVATION_REQUIRED) {
            // Standard user-initiated per-child UAC elevation via ShellExecuteExW
            SHELLEXECUTEINFOW sei{};
            sei.cbSize = sizeof(sei);
            sei.fMask = SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC;
            sei.lpVerb = L"runas";
            sei.lpFile = exe_path.c_str();
            sei.lpParameters = args.empty() ? nullptr : args.c_str();
            sei.nShow = SW_SHOWNORMAL;
            if (!ShellExecuteExW(&sei)) {
                DWORD se_err = GetLastError();
                if (h_job) CloseHandle(h_job);
                if (se_err == ERROR_CANCELLED) {
                    out_result->was_cancelled = 1;
                    copy_wide_to_utf8_buf(out_result->message, L"UAC elevation prompt was cancelled by the user.");
                    return JC_ERROR_CANCELLED;
                }
                copy_wide_to_utf8_buf(out_result->message, L"Failed to launch elevated uninstaller.");
                return JC_ERROR_PERMISSION_DENIED;
            }
            proc_handle = sei.hProcess;
            if (proc_handle) {
                root_pid = GetProcessId(proc_handle);
            }
        } else {
            if (h_job) CloseHandle(h_job);
            std::wstring msg = L"Failed to start uninstaller executable (Win32 error " +
                               std::to_wstring(err) + L").";
            copy_wide_to_utf8_buf(out_result->message, msg);
            return JC_ERROR_IO_ERROR;
        }
    }

    out_result->launched = 1;
    const uint32_t timeout_ms = options->timeout_ms > 0 ? options->timeout_ms : 300000U;
    const auto deadline = t0 + std::chrono::milliseconds(timeout_ms);

    bool cancelled = false;
    bool timed_out = false;
    std::wstring exe_dir_lower;
    if (!is_generic_runner_exe(exe_path)) {
        exe_dir_lower = to_lower_w(std::filesystem::path(exe_path).parent_path().wstring());
    }

    if (proc_handle) {
        if (wait_handle_with_cancel(proc_handle, options->cancel_token, deadline, cancelled, timed_out)) {
            DWORD code = 0;
            if (GetExitCodeProcess(proc_handle, &code)) {
                out_result->exit_code = static_cast<int32_t>(code);
            }
            out_result->exited = 1;
        }
        CloseHandle(proc_handle);
    }

    // Geek WaitForProcessAndChildren heuristic: wait for spawned child processes before leftover scan
    if (!cancelled && !timed_out && options->wait_for_children != 0 && root_pid != 0) {
        std::set<DWORD> waited_pids;
        for (int pass = 0; pass < 3; ++pass) {
            auto children = find_child_pids(root_pid, exe_dir_lower);
            bool waited_any_this_pass = false;
            for (DWORD cpid : children) {
                if (!waited_pids.insert(cpid).second) {
                    continue;
                }
                HANDLE ch = OpenProcess(SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION, FALSE, cpid);
                if (!ch) {
                    continue;
                }
                waited_any_this_pass = true;
                out_result->child_processes_waited++;
                wait_handle_with_cancel(ch, options->cancel_token, deadline, cancelled, timed_out);
                CloseHandle(ch);
                if (cancelled || timed_out) {
                    break;
                }
            }
            if (cancelled || timed_out || !waited_any_this_pass) {
                break;
            }
        }
    }

    if (h_job) {
        CloseHandle(h_job);
    }

    auto t1 = std::chrono::steady_clock::now();
    out_result->duration_ms = static_cast<uint64_t>(
        std::chrono::duration_cast<std::chrono::milliseconds>(t1 - t0).count()
    );

    if (cancelled) {
        out_result->was_cancelled = 1;
        copy_wide_to_utf8_buf(out_result->message, L"Uninstaller monitoring was cancelled.");
        return JC_ERROR_CANCELLED;
    }
    if (timed_out) {
        out_result->timed_out = 1;
        copy_wide_to_utf8_buf(out_result->message, L"Timed out waiting for uninstaller process.");
        return JC_ERROR_IO_ERROR;
    }

    copy_wide_to_utf8_buf(out_result->message, L"Uninstaller completed.");
    return JC_OK;
}

jc_status_t scan_app_leftovers(
    const jc_leftover_scan_options_t* options,
    std::vector<jc_leftover_item_t>& out_items,
    uint64_t& out_total_bytes,
    bool& out_was_cancelled
) {
    out_items.clear();
    out_total_bytes = 0;
    out_was_cancelled = false;

    const std::wstring app_name = utf8_to_wide(options->app_name);
    const std::wstring publisher = utf8_to_wide(options->publisher);
    const std::wstring install_loc = utf8_to_wide(options->install_location);
    const uint32_t max_depth = options->max_depth > 0 ? options->max_depth : 6U;

    const HRESULT com_hr = CoInitializeEx(nullptr, COINIT_APARTMENTTHREADED);
    const bool com_init = (com_hr == S_OK || com_hr == S_FALSE);

    std::set<std::wstring> seen_paths;
    std::wstring norm_install_loc;

    if (!install_loc.empty()) {
        std::filesystem::path ipath(strip_quotes_w(install_loc));
        if (safety::is_safe_cleanup_root(ipath) && is_safe_app_directory(ipath)) {
            norm_install_loc = normalize_path_key(ipath);
            collect_files_in_approved_dir(
                ipath, JC_LEFTOVER_INSTALL_DIR, max_depth,
                options->cancel_token, out_items, seen_paths, out_total_bytes, out_was_cancelled
            );
        }
    }

    if (!out_was_cancelled) {
        if (options->test_roots_override && options->test_roots_override[0] != '\0') {
            // Isolated test mode: scan ONLY semicolon-separated temp roots
            std::wstring raw_roots = utf8_to_wide(options->test_roots_override);
            std::wstringstream ss(raw_roots);
            std::wstring token;
            while (std::getline(ss, token, L';')) {
                token = trim_w(token);
                if (token.empty()) continue;
                std::filesystem::path rpath(token);
                if (!safety::is_safe_cleanup_root(rpath)) {
                    continue;
                }
                scan_appdata_base(
                    rpath, JC_LEFTOVER_APPDATA_LOCAL, app_name, publisher, max_depth,
                    options->cancel_token, out_items, seen_paths, out_total_bytes, out_was_cancelled
                );
                if (out_was_cancelled) break;
                scan_shortcuts_dir(
                    rpath, app_name, norm_install_loc, max_depth,
                    options->cancel_token, out_items, seen_paths, out_total_bytes, out_was_cancelled
                );
                if (out_was_cancelled) break;
            }
        } else {
            // Standard production mode: allow-listed AppData, LocalAppData, ProgramData, Start Menu, Desktop
            const std::wstring local_app = get_env_w(L"LOCALAPPDATA");
            const std::wstring roam_app = get_env_w(L"APPDATA");
            const std::wstring prog_data = get_env_w(L"ProgramData");

            if (!local_app.empty() && !out_was_cancelled) {
                scan_appdata_base(
                    local_app, JC_LEFTOVER_APPDATA_LOCAL, app_name, publisher, max_depth,
                    options->cancel_token, out_items, seen_paths, out_total_bytes, out_was_cancelled
                );
            }
            if (!roam_app.empty() && !out_was_cancelled) {
                scan_appdata_base(
                    roam_app, JC_LEFTOVER_APPDATA_ROAMING, app_name, publisher, max_depth,
                    options->cancel_token, out_items, seen_paths, out_total_bytes, out_was_cancelled
                );
            }
            if (!prog_data.empty() && !out_was_cancelled) {
                scan_appdata_base(
                    prog_data, JC_LEFTOVER_PROGRAM_DATA, app_name, publisher, max_depth,
                    options->cancel_token, out_items, seen_paths, out_total_bytes, out_was_cancelled
                );
            }

            const std::wstring start_user = get_known_folder_w(FOLDERID_Programs);
            const std::wstring start_common = get_known_folder_w(FOLDERID_CommonPrograms);
            const std::wstring desktop_user = get_known_folder_w(FOLDERID_Desktop);
            const std::wstring desktop_common = get_known_folder_w(FOLDERID_PublicDesktop);
            for (const auto& sc_dir : {start_user, start_common, desktop_user, desktop_common}) {
                if (!sc_dir.empty() && !out_was_cancelled) {
                    scan_shortcuts_dir(
                        sc_dir, app_name, norm_install_loc, 3,
                        options->cancel_token, out_items, seen_paths, out_total_bytes, out_was_cancelled
                    );
                }
            }
        }
    }

    if (com_init) {
        CoUninitialize();
    }

    return out_was_cancelled ? JC_ERROR_CANCELLED : JC_OK;
}

namespace {

bool render_hicon_to_rgba32(HICON hicon, uint8_t* out_rgba, size_t out_len) {
    if (!hicon || !out_rgba || out_len < JC_APP_ICON_BYTES) {
        return false;
    }

    const int w = static_cast<int>(JC_APP_ICON_SIZE);
    const int h = static_cast<int>(JC_APP_ICON_SIZE);

    BITMAPINFO bmi{};
    bmi.bmiHeader.biSize = sizeof(BITMAPINFOHEADER);
    bmi.bmiHeader.biWidth = w;
    bmi.bmiHeader.biHeight = -h; // Top-down DIB
    bmi.bmiHeader.biPlanes = 1;
    bmi.bmiHeader.biBitCount = 32;
    bmi.bmiHeader.biCompression = BI_RGB;

    HDC screen_dc = GetDC(nullptr);
    if (!screen_dc) {
        return false;
    }
    HDC dc_black = CreateCompatibleDC(screen_dc);
    HDC dc_white = CreateCompatibleDC(screen_dc);
    void* bits_black = nullptr;
    void* bits_white = nullptr;
    HBITMAP bmp_black = CreateDIBSection(screen_dc, &bmi, DIB_RGB_COLORS, &bits_black, nullptr, 0);
    HBITMAP bmp_white = CreateDIBSection(screen_dc, &bmi, DIB_RGB_COLORS, &bits_white, nullptr, 0);

    bool ok = false;
    if (dc_black && dc_white && bmp_black && bmp_white && bits_black && bits_white) {
        HGDIOBJ old_b = SelectObject(dc_black, bmp_black);
        HGDIOBJ old_w = SelectObject(dc_white, bmp_white);

        const size_t px_count = static_cast<size_t>(w * h);
        std::memset(bits_black, 0x00, px_count * 4);
        auto* pw_init = static_cast<uint32_t*>(bits_white);
        for (size_t i = 0; i < px_count; ++i) {
            pw_init[i] = 0x00FFFFFFU;
        }

        if (DrawIconEx(dc_black, 0, 0, hicon, w, h, 0, nullptr, DI_NORMAL) &&
            DrawIconEx(dc_white, 0, 0, hicon, w, h, 0, nullptr, DI_NORMAL)) {
            GdiFlush();
            const auto* pb = static_cast<const uint8_t*>(bits_black);
            const auto* pw = static_cast<const uint8_t*>(bits_white);
            bool any_opaque = false;

            for (size_t i = 0; i < px_count; ++i) {
                const size_t idx = i * 4;
                // DIB BGRA layout
                const int bb = pb[idx + 0];
                const int gb = pb[idx + 1];
                const int rb = pb[idx + 2];

                const int bw = pw[idx + 0];
                const int gw = pw[idx + 1];
                const int rw = pw[idx + 2];

                const int diff = ((rw - rb) + (gw - gb) + (bw - bb)) / 3;
                int alpha = 255 - diff;
                if (alpha < 0) alpha = 0;
                if (alpha > 255) alpha = 255;

                uint8_t r_out = 0;
                uint8_t g_out = 0;
                uint8_t b_out = 0;
                if (alpha > 0) {
                    any_opaque = true;
                    const int un_r = (rb * 255 + alpha / 2) / alpha;
                    const int un_g = (gb * 255 + alpha / 2) / alpha;
                    const int un_b = (bb * 255 + alpha / 2) / alpha;
                    r_out = static_cast<uint8_t>((std::min)(255, (std::max)(0, un_r)));
                    g_out = static_cast<uint8_t>((std::min)(255, (std::max)(0, un_g)));
                    b_out = static_cast<uint8_t>((std::min)(255, (std::max)(0, un_b)));
                }

                out_rgba[idx + 0] = r_out;
                out_rgba[idx + 1] = g_out;
                out_rgba[idx + 2] = b_out;
                out_rgba[idx + 3] = static_cast<uint8_t>(alpha);
            }
            ok = any_opaque;
        }

        SelectObject(dc_black, old_b);
        SelectObject(dc_white, old_w);
    }

    if (bmp_black) DeleteObject(bmp_black);
    if (bmp_white) DeleteObject(bmp_white);
    if (dc_black) DeleteDC(dc_black);
    if (dc_white) DeleteDC(dc_white);
    ReleaseDC(nullptr, screen_dc);
    return ok;
}

typedef UINT(WINAPI* PrivateExtractIconsWPtr)(
    LPCWSTR szFileName, int nIconIndex, int cxIcon, int cyIcon,
    HICON* phicon, UINT* piconid, UINT nIcons, UINT flags
);

} // namespace

jc_status_t extract_app_icon(
    const char* icon_source,
    jc_app_icon_t* out_icon
) {
    out_icon->width = JC_APP_ICON_SIZE;
    out_icon->height = JC_APP_ICON_SIZE;
    out_icon->has_icon = 0;
    std::memset(out_icon->rgba_pixels, 0, sizeof(out_icon->rgba_pixels));

    std::wstring spec = utf8_to_wide(icon_source);
    std::wstring file_path;
    int icon_index = 0;
    if (!parse_icon_spec(spec, file_path, icon_index) || !file_exists_non_dir(file_path)) {
        return JC_OK;
    }

    const HRESULT com_hr = CoInitializeEx(nullptr, COINIT_APARTMENTTHREADED);
    const bool com_init = (com_hr == S_OK || com_hr == S_FALSE);

    HICON hicon = nullptr;

    // 1. Try PrivateExtractIconsW (handles exact 32x32 + negative resource IDs)
    HMODULE user32 = GetModuleHandleW(L"user32.dll");
    if (user32) {
#if defined(__GNUC__)
#pragma GCC diagnostic push
#pragma GCC diagnostic ignored "-Wcast-function-type"
#endif
        auto pfn_pei = reinterpret_cast<PrivateExtractIconsWPtr>(
            GetProcAddress(user32, "PrivateExtractIconsW")
        );
#if defined(__GNUC__)
#pragma GCC diagnostic pop
#endif
        if (pfn_pei) {
            UINT icon_id = 0;
            UINT count = pfn_pei(
                file_path.c_str(), icon_index,
                static_cast<int>(JC_APP_ICON_SIZE), static_cast<int>(JC_APP_ICON_SIZE),
                &hicon, &icon_id, 1, 0
            );
            if (count == 0) {
                hicon = nullptr;
            }
        }
    }

    // 2. Fallback to ExtractIconExW
    if (!hicon) {
        ExtractIconExW(file_path.c_str(), icon_index, &hicon, nullptr, 1);
    }

    // 3. Fallback to SHGetFileInfoW for .ico / default executable icon
    if (!hicon) {
        SHFILEINFOW sfi{};
        if (SHGetFileInfoW(file_path.c_str(), 0, &sfi, sizeof(sfi), SHGFI_ICON | SHGFI_LARGEICON)) {
            hicon = sfi.hIcon;
        }
    }

    if (hicon) {
        if (render_hicon_to_rgba32(hicon, out_icon->rgba_pixels, sizeof(out_icon->rgba_pixels))) {
            out_icon->has_icon = 1;
        }
        DestroyIcon(hicon);
    }

    if (com_init) {
        CoUninitialize();
    }
    return JC_OK;
}

jc_status_t estimate_app_size(
    const char* install_location,
    uint64_t* out_size_bytes
) {
    *out_size_bytes = 0;
    std::wstring wide_loc = expand_env_string_w(strip_quotes_w(utf8_to_wide(install_location)));
    if (wide_loc.empty()) {
        return JC_ERROR_INVALID_ARGUMENT;
    }
    std::filesystem::path dir(wide_loc);
    std::error_code ec;
    if (!std::filesystem::exists(dir, ec) || !std::filesystem::is_directory(dir, ec)) {
        return JC_OK;
    }
    if (!safety::is_safe_cleanup_root(dir) || !is_safe_app_directory(dir)) {
        return JC_ERROR_INVALID_ARGUMENT;
    }
    *out_size_bytes = calculate_dir_size_bounded(dir, 8);
    return JC_OK;
}

} // namespace junkscleaner::platform

#endif // _WIN32
