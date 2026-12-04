#include "junkscleaner/jc_api.h"
#include <chrono>
#include <cstring>
#include <filesystem>
#include <fstream>
#include <iostream>
#include <string>

#ifdef _WIN32
#define WIN32_LEAN_AND_MEAN
#include <windows.h>
#endif

#define TEST_ASSERT(cond, msg) \
    do { \
        if (!(cond)) { \
            std::cerr << "FAILED: " << msg << " (" << #cond << ") at " << __FILE__ << ":" << __LINE__ << std::endl; \
            return 1; \
        } \
    } while (0)

namespace fs = std::filesystem;

int main() {
    std::cout << "[TEST] Starting Uninstaller & Leftover Safety Tests..." << std::endl;

    // 1. ABI validation tests
    {
        jc_app_list_result_t* res = nullptr;
        TEST_ASSERT(jc_list_installed_apps(nullptr, &res) == JC_ERROR_INVALID_ARGUMENT, "Null options rejected");

        jc_app_list_options_t bad_opts{};
        bad_opts.struct_size = 4;
        bad_opts.abi_version = JC_CURRENT_ABI_VERSION;
        TEST_ASSERT(jc_list_installed_apps(&bad_opts, &res) == JC_ERROR_INVALID_ARGUMENT, "Bad struct_size rejected");

        bad_opts.struct_size = sizeof(bad_opts);
        bad_opts.abi_version = 0xDEADBEEF;
        TEST_ASSERT(jc_list_installed_apps(&bad_opts, &res) == JC_ERROR_ABI_MISMATCH, "Bad ABI version rejected");
    }

#ifdef _WIN32
    const auto stamp = std::to_string(std::chrono::system_clock::now().time_since_epoch().count());
    fs::path temp_base = fs::temp_directory_path() / ("jc_test_uninst_" + stamp);
    fs::path fixture_dir = temp_base / "fixtures";
    fs::path install_dir = temp_base / "ProgramRoot" / "TestSampleApp";
    fs::path search_root = temp_base / "SearchRoot";
    fs::path leftover_app_dir = search_root / "TestSampleApp";
    fs::path unrelated_app_dir = search_root / "UnrelatedApp";
    fs::path external_dir = temp_base / "External";

    fs::create_directories(fixture_dir);
    fs::create_directories(install_dir / "bin");
    fs::create_directories(leftover_app_dir / "logs");
    fs::create_directories(unrelated_app_dir);
    fs::create_directories(external_dir);

    fs::path canary = external_dir / "canary.txt";
    {
        std::ofstream f(canary);
        f << "DO_NOT_DELETE";
    }
    fs::path keep_other = unrelated_app_dir / "keep.dat";
    {
        std::ofstream f(keep_other);
        f << "KEEP_UNRELATED";
    }
    fs::path bin_file = install_dir / "bin" / "app.dll";
    {
        std::ofstream f(bin_file);
        f << "123456";
    }
    fs::path cache_file = leftover_app_dir / "logs" / "trace.log";
    {
        std::ofstream f(cache_file);
        f << "1234567890";
    }

    std::error_code sym_ec;
    fs::create_symlink(canary, install_dir / "escape_link.dat", sym_ec);

    // 2. Fixture app enumeration, deduplication, MSI synthesis, and unsafe InstallLocation filtering
    {
        {
            std::ofstream f(fixture_dir / "app_32.app");
            f << "DisplayName=Test Sample App\n";
            f << "Publisher=Acme Software\n";
            f << "DisplayVersion=1.0.1\n";
            f << "Hive=HKLM32\n";
            f << "UninstallString=\"C:\\NonExistent\\uninst.exe\" /S\n";
        }
        {
            std::ofstream f(fixture_dir / "app_64.app");
            f << "DisplayName=Test Sample App\n";
            f << "Publisher=Acme Software\n";
            f << "DisplayVersion=1.0.1\n";
            f << "Hive=HKLM64\n";
            f << "InstallLocation=" << install_dir.string() << "\n";
            f << "UninstallString=\"C:\\NonExistent\\uninst.exe\" /S\n";
            f << "QuietUninstallString=\"C:\\NonExistent\\uninst.exe\" /S\n";
        }
        {
            std::ofstream f(fixture_dir / "app_v2.app");
            f << "DisplayName=Test Sample App\n";
            f << "Publisher=Acme Software\n";
            f << "DisplayVersion=2.0.0\n";
            f << "Hive=HKLM64\n";
            f << "UninstallString=\"C:\\NonExistent\\uninst_v2.exe\" /S\n";
        }
        {
            std::ofstream f(fixture_dir / "broken_no_uninst.app");
            f << "DisplayName=Broken Legacy Utility\n";
            f << "Publisher=Legacy Corp\n";
            f << "DisplayVersion=0.9\n";
            f << "Hive=HKCU\n";
        }
        {
            std::ofstream f(fixture_dir / "sys_comp.app");
            f << "DisplayName=Hidden System Driver\n";
            f << "SystemComponent=1\n";
            f << "UninstallString=rundll32.exe\n";
        }
        {
            std::ofstream f(fixture_dir / "msi_app.app");
            f << "Subkey={11111111-2222-3333-4444-555555555555}\n";
            f << "DisplayName=Sample MSI Product\n";
            f << "Publisher=MSI Vendor\n";
            f << "WindowsInstaller=1\n";
            f << "InstallLocation=C:\\Windows\\System32\n";
        }

        std::string fixture_str = fixture_dir.string();
        jc_app_list_options_t opts{};
        opts.struct_size = sizeof(opts);
        opts.abi_version = JC_CURRENT_ABI_VERSION;
        opts.include_system_components = 0;
        opts.calculate_missing_sizes = 1;
        opts.test_root_override = fixture_str.c_str();

        jc_app_list_result_t* res = nullptr;
        jc_status_t st = jc_list_installed_apps(&opts, &res);
        TEST_ASSERT(st == JC_OK, "Fixture enumeration must succeed");
        TEST_ASSERT(res != nullptr, "Result pointer must not be null");
        TEST_ASSERT(res->app_count == 4,
                    "Must merge identical version 32/64, preserve side-by-side v2.0.0 & missing-uninstall app, exclude SystemComponent=1");

        bool found_msi = false;
        bool found_sample_v1 = false;
        bool found_sample_v2 = false;
        bool found_broken = false;
        for (uint32_t i = 0; i < res->app_count; ++i) {
            const auto& a = res->apps[i];
            if (std::string(a.display_name) == "Sample MSI Product") {
                found_msi = true;
                TEST_ASSERT(a.installer_type == JC_INSTALLER_MSI, "MSI installer type detected");
                TEST_ASSERT(std::string(a.product_code) == "{11111111-2222-3333-4444-555555555555}",
                            "MSI product_code extracted");
                TEST_ASSERT(std::string(a.uninstall_string).find("/X{11111111-2222-3333-4444-555555555555}") != std::string::npos,
                            "MSI /X{GUID} synthesized");
                TEST_ASSERT(a.can_uninstall == 1, "MSI app marked uninstallable");
                TEST_ASSERT(std::string(a.install_location).empty(),
                            "Unsafe System32 InstallLocation must be stripped");
            } else if (std::string(a.display_name) == "Test Sample App" && std::string(a.display_version) == "1.0.1") {
                found_sample_v1 = true;
                TEST_ASSERT(a.hive == JC_HIVE_HKLM_64, "Deduplication prefers 64-bit richer entry");
                TEST_ASSERT(a.has_quiet_uninstall == 1, "QuietUninstallString detected");
                TEST_ASSERT(a.can_uninstall == 1, "Standard app marked uninstallable");
                TEST_ASSERT(a.estimated_size_bytes >= 6, "Size computed cleanly from safe InstallLocation");
            } else if (std::string(a.display_name) == "Test Sample App" && std::string(a.display_version) == "2.0.0") {
                found_sample_v2 = true;
                TEST_ASSERT(a.can_uninstall == 1, "Side-by-side v2.0.0 preserved");
            } else if (std::string(a.display_name) == "Broken Legacy Utility") {
                found_broken = true;
                TEST_ASSERT(a.can_uninstall == 0, "Entry without UninstallString kept with can_uninstall = 0");
            }
        }
        TEST_ASSERT(found_msi && found_sample_v1 && found_sample_v2 && found_broken,
                    "All expected Win32/MSI/side-by-side/broken apps present");
        jc_free_app_list_result(res);
    }

    // 3. Leftover scanner + dry run + adversarial path check + cleanup
    {
        std::string inst_str = install_dir.string();
        std::string sr_str = search_root.string();

        jc_leftover_scan_options_t scan_opts{};
        scan_opts.struct_size = sizeof(scan_opts);
        scan_opts.abi_version = JC_CURRENT_ABI_VERSION;
        scan_opts.app_name = "TestSampleApp";
        scan_opts.publisher = "Acme Software";
        scan_opts.install_location = inst_str.c_str();
        scan_opts.test_roots_override = sr_str.c_str();
        scan_opts.max_depth = 6;

        jc_leftover_scan_result_t* lres = nullptr;
        jc_status_t st = jc_scan_app_leftovers(&scan_opts, &lres);
        TEST_ASSERT(st == JC_OK, "Leftover scan must succeed");
        TEST_ASSERT(lres != nullptr && lres->item_count == 2, "Must find exactly 2 regular leftover files (symlink excluded)");
        TEST_ASSERT(lres->total_estimated_bytes == 16, "Estimated bytes must be 6 + 10 = 16");

        // Dry run check
        jc_leftover_clean_options_t dry_opts{};
        dry_opts.struct_size = sizeof(dry_opts);
        dry_opts.abi_version = JC_CURRENT_ABI_VERSION;
        dry_opts.item_count = lres->item_count;
        dry_opts.items = lres->items;
        dry_opts.is_dry_run = 1;
        dry_opts.remove_empty_dirs = 1;

        jc_cleanup_report_t report{};
        report.struct_size = sizeof(report);
        report.abi_version = JC_CURRENT_ABI_VERSION;
        TEST_ASSERT(jc_execute_leftover_cleanup(&dry_opts, &report) == JC_OK, "Leftover dry run succeeds");
        TEST_ASSERT(report.deleted_count == 2 && fs::exists(bin_file) && fs::exists(cache_file), "Dry run keeps files");

        // Adversarial spoofed leftover item check
        jc_leftover_item_t spoof{};
        std::strncpy(spoof.full_path, canary.string().c_str(), sizeof(spoof.full_path) - 1);
        std::strncpy(spoof.approved_root, "C:\\Windows\\System32", sizeof(spoof.approved_root) - 1);
        spoof.category = JC_LEFTOVER_INSTALL_DIR;
        jc_leftover_clean_options_t bad_clean{};
        bad_clean.struct_size = sizeof(bad_clean);
        bad_clean.abi_version = JC_CURRENT_ABI_VERSION;
        bad_clean.item_count = 1;
        bad_clean.items = &spoof;
        bad_clean.is_dry_run = 0;

        jc_cleanup_report_t bad_report{};
        bad_report.struct_size = sizeof(bad_report);
        bad_report.abi_version = JC_CURRENT_ABI_VERSION;
        jc_status_t bad_st = jc_execute_leftover_cleanup(&bad_clean, &bad_report);
        TEST_ASSERT(bad_st == JC_ERROR_PARTIAL_SUCCESS && bad_report.skipped_count == 1, "Unsafe approved_root skipped");
        TEST_ASSERT(fs::exists(canary), "Canary file untouched");

        // Actual confirmed cleanup
        dry_opts.is_dry_run = 0;
        jc_status_t clean_st = jc_execute_leftover_cleanup(&dry_opts, &report);
        TEST_ASSERT(clean_st == JC_OK, "Confirmed leftover cleanup succeeds");
        TEST_ASSERT(report.deleted_count == 2 && report.actual_bytes_deleted == 16, "Both leftover files deleted");
        TEST_ASSERT(!fs::exists(bin_file) && !fs::exists(cache_file), "Leftover files removed");
        TEST_ASSERT(!fs::exists(leftover_app_dir), "Empty leftover app dir pruned");
        TEST_ASSERT(fs::exists(keep_other), "Unrelated app dir untouched");
        TEST_ASSERT(fs::exists(canary), "External canary untouched");

        jc_free_leftover_scan_result(lres);
    }

    // 4. Uninstaller runner sanity test (benign read-only executable)
    {
        jc_uninstall_options_t uopts{};
        uopts.struct_size = sizeof(uopts);
        uopts.abi_version = JC_CURRENT_ABI_VERSION;
        uopts.uninstall_command = "C:\\Windows\\System32\\where.exe /Q cmd.exe";
        uopts.wait_for_children = 1;
        uopts.timeout_ms = 5000;

        jc_uninstall_result_t ures{};
        ures.struct_size = sizeof(ures);
        ures.abi_version = JC_CURRENT_ABI_VERSION;
        jc_status_t ust = jc_run_app_uninstaller(&uopts, &ures);
        TEST_ASSERT(ust == JC_OK && ures.launched == 1 && ures.exited == 1 && ures.exit_code == 0,
                    "Benign native process execution and exit wait succeeded");
    }

    // 5. Application icon extraction & directory size estimation
    {
        jc_app_icon_t icon{};
        icon.struct_size = sizeof(icon);
        icon.abi_version = JC_CURRENT_ABI_VERSION;
        TEST_ASSERT(jc_extract_app_icon("C:\\Windows\\System32\\shell32.dll,0", &icon) == JC_OK,
                    "Icon extraction returns JC_OK");
        TEST_ASSERT(icon.width == JC_APP_ICON_SIZE && icon.height == JC_APP_ICON_SIZE,
                    "Extracted icon dimensions are 32x32");
        TEST_ASSERT(icon.has_icon == 1, "System icon bitmap extracted");

        bool has_visible_pixel = false;
        for (size_t i = 3; i < sizeof(icon.rgba_pixels); i += 4) {
            if (icon.rgba_pixels[i] != 0) {
                has_visible_pixel = true;
                break;
            }
        }
        TEST_ASSERT(has_visible_pixel, "Extracted RGBA bitmap has non-zero alpha");

        jc_app_icon_t missing_icon{};
        missing_icon.struct_size = sizeof(missing_icon);
        missing_icon.abi_version = JC_CURRENT_ABI_VERSION;
        TEST_ASSERT(jc_extract_app_icon("C:\\NonExistent\\missing.exe,0", &missing_icon) == JC_OK,
                    "Missing icon file fails gracefully");
        TEST_ASSERT(missing_icon.has_icon == 0, "Missing icon sets has_icon = 0");

        uint64_t est_bytes = 0;
        std::string safe_dir = external_dir.string();
        TEST_ASSERT(jc_estimate_app_size(safe_dir.c_str(), &est_bytes) == JC_OK,
                    "Safe directory size estimate succeeds");
        TEST_ASSERT(est_bytes >= 13, "Estimated bytes includes canary.txt");

        uint64_t sys_bytes = 0;
        TEST_ASSERT(jc_estimate_app_size("C:\\Windows\\System32", &sys_bytes) == JC_ERROR_INVALID_ARGUMENT,
                    "Unsafe System32 directory size check rejected");
    }

    // 6. Registry leftover scanner + dry run + production allow-list safety + cleanup in isolated temp sandbox
    {
        jc_registry_scan_result_t* bad_res = nullptr;
        TEST_ASSERT(jc_scan_app_registry_leftovers(nullptr, &bad_res) == JC_ERROR_INVALID_ARGUMENT,
                    "Null registry scan options must fail");

        fs::path reg_sandbox_dir = temp_base / "RegSandbox";
        fs::create_directories(reg_sandbox_dir / "Acme Software" / "TestSampleApp" / "Config");
        fs::create_directories(reg_sandbox_dir / "TestSampleApp" / "Settings");
        fs::create_directories(reg_sandbox_dir / "Uninstall" / "TestSampleApp");
        fs::create_directories(reg_sandbox_dir / "UnrelatedVendor" / "KeepProduct");

        std::string reg_sandbox = reg_sandbox_dir.string();

        jc_registry_scan_options_t rscan{};
        rscan.struct_size = sizeof(rscan);
        rscan.abi_version = JC_CURRENT_ABI_VERSION;
        rscan.app_name = "TestSampleApp";
        rscan.publisher = "Acme Software";
        std::string fake_uninst_reg = reg_sandbox + "\\Uninstall\\TestSampleApp";
        rscan.registry_key_path = fake_uninst_reg.c_str();
        rscan.source_hive = JC_HIVE_HKCU;
        rscan.is_force_removal = 1;
        rscan.test_reg_root_override = reg_sandbox.c_str();

        jc_registry_scan_result_t* rres = nullptr;
        TEST_ASSERT(jc_scan_app_registry_leftovers(&rscan, &rres) == JC_OK,
                    "Registry leftover scan inside isolated sandbox succeeds");
        TEST_ASSERT(rres != nullptr && rres->item_count == 3,
                    "Vendor\\App, Direct App, and Uninstall keys discovered (expected 3)");

        bool matched_unrelated = false;
        for (uint32_t i = 0; i < rres->item_count; ++i) {
            if (std::string(rres->items[i].key_path).find("UnrelatedVendor") != std::string::npos) {
                matched_unrelated = true;
            }
        }
        TEST_ASSERT(!matched_unrelated, "Unrelated vendor registry key must NOT be matched");

        // Verify dry-run leaves fixture keys intact
        jc_registry_clean_options_t dry_clean{};
        dry_clean.struct_size = sizeof(dry_clean);
        dry_clean.abi_version = JC_CURRENT_ABI_VERSION;
        dry_clean.item_count = rres->item_count;
        dry_clean.is_dry_run = 1;
        dry_clean.items = rres->items;
        dry_clean.test_reg_root_override = reg_sandbox.c_str();

        jc_cleanup_report_t dry_report{};
        dry_report.struct_size = sizeof(dry_report);
        dry_report.abi_version = JC_CURRENT_ABI_VERSION;
        TEST_ASSERT(jc_execute_registry_cleanup(&dry_clean, &dry_report) == JC_OK,
                    "Registry cleanup dry run succeeds");
        TEST_ASSERT(dry_report.deleted_count == rres->item_count, "Dry run reports planned items");
        TEST_ASSERT(fs::exists(reg_sandbox_dir / "Acme Software" / "TestSampleApp" / "Config"),
                    "Dry run must NOT delete keys");

        // Verify production allow-list rejects protected Windows keys when test_reg_root_override is NULL
        jc_registry_leftover_item_t spoofed{};
        spoofed.hive = JC_REG_HIVE_HKLM_64;
        spoofed.is_value = 0;
        std::snprintf(spoofed.key_path, sizeof(spoofed.key_path),
                      "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Run");
        jc_registry_clean_options_t bad_clean{};
        bad_clean.struct_size = sizeof(bad_clean);
        bad_clean.abi_version = JC_CURRENT_ABI_VERSION;
        bad_clean.item_count = 1;
        bad_clean.is_dry_run = 0;
        bad_clean.items = &spoofed;
        bad_clean.test_reg_root_override = nullptr;
        jc_cleanup_report_t bad_report{};
        bad_report.struct_size = sizeof(bad_report);
        bad_report.abi_version = JC_CURRENT_ABI_VERSION;
        TEST_ASSERT(jc_execute_registry_cleanup(&bad_clean, &bad_report) == JC_ERROR_PARTIAL_SUCCESS,
                    "Cleanup blocks unsafe production registry target with PARTIAL_SUCCESS");
        TEST_ASSERT(bad_report.skipped_count == 1 && bad_report.deleted_count == 0,
                    "Unsafe Windows system registry path must be skipped without touching OS");

        // Real cleanup in isolated sandbox
        jc_registry_clean_options_t real_clean = dry_clean;
        real_clean.is_dry_run = 0;
        jc_cleanup_report_t real_report{};
        real_report.struct_size = sizeof(real_report);
        real_report.abi_version = JC_CURRENT_ABI_VERSION;
        TEST_ASSERT(jc_execute_registry_cleanup(&real_clean, &real_report) == JC_OK,
                    "Sandbox registry cleanup succeeds");
        TEST_ASSERT(real_report.deleted_count == rres->item_count && real_report.failed_count == 0,
                    "All matched sandbox registry entries deleted cleanly");
        TEST_ASSERT(!fs::exists(reg_sandbox_dir / "Acme Software" / "TestSampleApp"),
                    "Vendor\\App sandbox key removed");
        TEST_ASSERT(!fs::exists(reg_sandbox_dir / "TestSampleApp"),
                    "Direct App sandbox key removed");
        TEST_ASSERT(!fs::exists(reg_sandbox_dir / "Uninstall" / "TestSampleApp"),
                    "Uninstall sandbox key removed");
        TEST_ASSERT(fs::exists(reg_sandbox_dir / "UnrelatedVendor" / "KeepProduct"),
                    "Unrelated sandbox key preserved intact");

        jc_free_registry_scan_result(rres);
    }

    std::error_code rm_ec;
    fs::remove_all(temp_base, rm_ec);
#else
    // Linux: uninstaller operations must explicitly return JC_ERROR_UNSUPPORTED
    {
        jc_app_list_options_t opts{};
        opts.struct_size = sizeof(opts);
        opts.abi_version = JC_CURRENT_ABI_VERSION;
        jc_app_list_result_t* res = nullptr;
        TEST_ASSERT(jc_list_installed_apps(&opts, &res) == JC_ERROR_UNSUPPORTED,
                    "Linux jc_list_installed_apps must return JC_ERROR_UNSUPPORTED");

        jc_app_icon_t icon{};
        icon.struct_size = sizeof(icon);
        icon.abi_version = JC_CURRENT_ABI_VERSION;
        TEST_ASSERT(jc_extract_app_icon("/usr/bin/true,0", &icon) == JC_ERROR_UNSUPPORTED,
                    "Linux jc_extract_app_icon must return JC_ERROR_UNSUPPORTED");

        uint64_t est = 0;
        TEST_ASSERT(jc_estimate_app_size("/tmp", &est) == JC_ERROR_UNSUPPORTED,
                    "Linux jc_estimate_app_size must return JC_ERROR_UNSUPPORTED");

        jc_uninstall_options_t uopts{};
        uopts.struct_size = sizeof(uopts);
        uopts.abi_version = JC_CURRENT_ABI_VERSION;
        uopts.uninstall_command = "/bin/true";
        jc_uninstall_result_t ures{};
        ures.struct_size = sizeof(ures);
        ures.abi_version = JC_CURRENT_ABI_VERSION;
        TEST_ASSERT(jc_run_app_uninstaller(&uopts, &ures) == JC_ERROR_UNSUPPORTED,
                    "Linux jc_run_app_uninstaller must return JC_ERROR_UNSUPPORTED");

        jc_leftover_scan_options_t lopts{};
        lopts.struct_size = sizeof(lopts);
        lopts.abi_version = JC_CURRENT_ABI_VERSION;
        lopts.app_name = "SampleApp";
        jc_leftover_scan_result_t* lres = nullptr;
        TEST_ASSERT(jc_scan_app_leftovers(&lopts, &lres) == JC_ERROR_UNSUPPORTED,
                    "Linux jc_scan_app_leftovers must return JC_ERROR_UNSUPPORTED");

        jc_registry_scan_options_t ropts{};
        ropts.struct_size = sizeof(ropts);
        ropts.abi_version = JC_CURRENT_ABI_VERSION;
        ropts.app_name = "SampleApp";
        jc_registry_scan_result_t* rres = nullptr;
        TEST_ASSERT(jc_scan_app_registry_leftovers(&ropts, &rres) == JC_ERROR_UNSUPPORTED,
                    "Linux jc_scan_app_registry_leftovers must return JC_ERROR_UNSUPPORTED");
    }
#endif
    std::cout << "[PASS] All Uninstaller & Leftover Safety Tests passed!" << std::endl;
    return 0;
}
