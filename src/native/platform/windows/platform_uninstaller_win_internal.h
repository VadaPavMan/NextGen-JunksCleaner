#pragma once

#if defined(_WIN32)

#include "platform/platform_uninstaller.h"
#include <windows.h>
#include <string>
#include <vector>

namespace junkscleaner::platform::win_internal {

struct AppRecord {
    std::wstring subkey_name;
    std::wstring app_id;
    std::wstring display_name;
    std::wstring publisher;
    std::wstring display_version;
    std::wstring install_date;
    std::wstring install_location;
    std::wstring uninstall_string;
    std::wstring quiet_uninstall_string;
    std::wstring display_icon;
    std::wstring resolved_icon_source;
    std::wstring registry_key_path;
    std::wstring product_code;
    std::wstring package_full_name;
    uint64_t estimated_size_bytes{0};
    jc_app_installer_type_t installer_type{JC_INSTALLER_UNKNOWN};
    jc_app_hive_t hive{JC_HIVE_UNKNOWN};
    jc_reg_hive_t reg_hive{JC_REG_HIVE_UNKNOWN};
    bool is_windows_installer{false};
    bool is_system_component{false};
    bool is_update{false};
    bool can_uninstall{false};
    bool is_store_app{false};

    int quality_score() const {
        int score = 0;
        if (hive != JC_HIVE_MSI_USERDATA) score += 6;
        if (!uninstall_string.empty()) score += 4;
        if (!quiet_uninstall_string.empty()) score += 2;
        if (!install_location.empty()) score += 4;
        if (!resolved_icon_source.empty()) score += 2;
        if (!publisher.empty()) score += 1;
        if (!display_version.empty()) score += 1;
        if (estimated_size_bytes > 0) score += 1;
        if (hive == JC_HIVE_HKLM_64) score += 2;
        else if (hive == JC_HIVE_HKCU) score += 1;
        return score;
    }
};

std::wstring utf8_to_wide(const char* utf8);
std::string wide_to_utf8(const std::wstring& wide);
std::wstring to_lower_w(std::wstring s);
std::wstring trim_w(const std::wstring& s);
std::wstring strip_quotes_w(std::wstring s);
std::wstring expand_env_string_w(const std::wstring& input);
bool file_exists_non_dir(const std::wstring& path);
bool is_generic_name_token(const std::wstring& lower_token);

std::wstring read_reg_string(HKEY key, const wchar_t* value_name);
bool read_reg_dword(HKEY key, const wchar_t* value_name, DWORD& out_val);
bool is_guid_subkey(const std::wstring& name);

std::wstring find_safe_install_location(
    const std::wstring& reg_install_loc,
    const std::wstring& uninstall_str,
    const std::wstring& display_icon,
    const std::wstring& display_name,
    const std::wstring& publisher
);

std::wstring resolve_icon_source(
    const std::wstring& display_icon,
    const std::wstring& install_location,
    const std::wstring& uninstall_string,
    const std::wstring& display_name,
    const std::wstring& subkey_name,
    bool is_windows_installer
);

uint64_t calculate_dir_size_bounded(const std::filesystem::path& root, uint32_t max_depth = 8);

std::wstring get_current_user_sid_w();
std::wstring unsquish_msi_guid(const std::wstring& squished);
std::wstring squish_msi_guid(const std::wstring& standard_guid);

void enumerate_msi_userdata(
    bool include_system_components,
    bool calculate_missing_sizes,
    std::vector<AppRecord>& out_records
);

void enumerate_store_apps(
    bool include_system_components,
    std::vector<AppRecord>& out_records
);

jc_status_t remove_store_app_package(
    const wchar_t* package_full_name,
    uint32_t timeout_ms,
    const volatile int32_t* cancel_token,
    jc_uninstall_result_t* out_result
);

bool is_safe_registry_target(
    const jc_registry_leftover_item_t& item,
    const wchar_t* test_reg_root_override
);

} // namespace junkscleaner::platform::win_internal

#endif // _WIN32
