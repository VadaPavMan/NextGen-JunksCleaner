#if defined(_WIN32)

#include "junkscleaner/jc_api.h"
#include "platform/platform_memory.h"
#include <windows.h>
#include <shellapi.h>
#include <cstring>
#include <cwchar>
#include <filesystem>
#include <fstream>
#include <sstream>
#include <string>
#include <vector>

namespace {

std::string escape_json(const char* src) {
    if (!src) return {};
    std::string out;
    for (const unsigned char* p = reinterpret_cast<const unsigned char*>(src); *p; ++p) {
        char c = static_cast<char>(*p);
        if (c == '\\') out += "\\\\";
        else if (c == '"') out += "\\\"";
        else if (c == '\n') out += "\\n";
        else if (c == '\r') out += "\\r";
        else if (c == '\t') out += "\\t";
        else if (*p >= 0x20) out.push_back(c);
    }
    return out;
}

void write_details_json(std::ostringstream& os, const jc_memory_details_t& d) {
    os << "{"
       << "\"timestamp_ms\":" << d.timestamp_ms << ","
       << "\"validity_flags\":" << d.validity_flags << ","
       << "\"memory_load_percent\":" << d.memory_load_percent << ","
       << "\"page_size_bytes\":" << d.page_size_bytes << ","
       << "\"physical_total_bytes\":" << d.physical_total_bytes << ","
       << "\"physical_available_bytes\":" << d.physical_available_bytes << ","
       << "\"pagefile_total_bytes\":" << d.pagefile_total_bytes << ","
       << "\"pagefile_available_bytes\":" << d.pagefile_available_bytes << ","
       << "\"commit_total_bytes\":" << d.commit_total_bytes << ","
       << "\"commit_limit_bytes\":" << d.commit_limit_bytes << ","
       << "\"system_cache_bytes\":" << d.system_cache_bytes << ","
       << "\"standby_bytes\":" << d.standby_bytes << ","
       << "\"modified_bytes\":" << d.modified_bytes << ","
       << "\"free_bytes\":" << d.free_bytes << ","
       << "\"zeroed_bytes\":" << d.zeroed_bytes
       << "}";
}

std::vector<std::string> load_exclusions(const std::wstring& path_w) {
    std::vector<std::string> items;
    if (path_w.empty()) return items;
    std::ifstream f{std::filesystem::path(path_w)};
    std::string line;
    while (std::getline(f, line)) {
        while (!line.empty() && (line.back() == '\r' || line.back() == ' ' || line.back() == '\t')) {
            line.pop_back();
        }
        size_t start = 0;
        while (start < line.size() && (line[start] == ' ' || line[start] == '\t')) {
            start++;
        }
        if (start < line.size()) {
            items.emplace_back(line.substr(start));
        }
    }
    return items;
}

void write_ex_result_json(
    std::ostringstream& os,
    jc_status_t st,
    const jc_memory_clean_ex_result_t& res
) {
    os << "{"
       << "\"is_elevated\":" << (junkscleaner::platform::is_process_elevated() ? "true" : "false") << ","
       << "\"overall_status\":" << static_cast<int>(st) << ","
       << "\"total_duration_ms\":" << res.total_duration_ms << ","
       << "\"operations_attempted\":" << res.operations_attempted << ","
       << "\"operations_succeeded\":" << res.operations_succeeded << ","
       << "\"operations_failed\":" << res.operations_failed << ","
       << "\"operations_unsupported\":" << res.operations_unsupported << ","
       << "\"before_details\":";
    write_details_json(os, res.before_details);
    os << ",\"after_details\":";
    write_details_json(os, res.after_details);
    os << ",\"op_reports\":[";
    for (uint32_t i = 0; i < res.op_report_count; ++i) {
        if (i > 0) os << ",";
        const auto& r = res.op_reports[i];
        os << "{"
           << "\"operation_flag\":" << r.operation_flag << ","
           << "\"op_status\":" << static_cast<int>(r.op_status) << ","
           << "\"native_status\":" << r.native_status << ","
           << "\"is_ntstatus\":" << (r.is_ntstatus ? "true" : "false") << ","
           << "\"duration_ms\":" << r.duration_ms << ","
           << "\"available_before_bytes\":" << r.available_before_bytes << ","
           << "\"available_after_bytes\":" << r.available_after_bytes << ","
           << "\"available_delta_bytes\":" << r.available_delta_bytes << ","
           << "\"items_processed\":" << r.items_processed << ","
           << "\"items_failed\":" << r.items_failed << ","
           << "\"message\":\"" << escape_json(r.message) << "\""
           << "}";
    }
    os << "]}";
}

} // namespace

int WINAPI WinMain(HINSTANCE, HINSTANCE, LPSTR, int) {
    int argc = 0;
    LPWSTR* argv = CommandLineToArgvW(GetCommandLineW(), &argc);
    if (!argv) {
        return 2;
    }

    uint32_t mask = 0;
    bool trim_own = false;
    bool benchmark = false;
    std::wstring exclusions_path;
    std::wstring output_path;

    for (int i = 1; i < argc; ++i) {
        std::wstring arg = argv[i];
        if (arg == L"--mask" && i + 1 < argc) {
            mask = static_cast<uint32_t>(std::wcstoul(argv[++i], nullptr, 10));
        } else if (arg == L"--exclusions-file" && i + 1 < argc) {
            exclusions_path = argv[++i];
        } else if (arg == L"--output-file" && i + 1 < argc) {
            output_path = argv[++i];
        } else if (arg == L"--trim-own") {
            trim_own = true;
        } else if (arg == L"--benchmark") {
            benchmark = true;
        }
    }
    LocalFree(argv);

    if (mask == 0 || output_path.empty()) {
        return 2;
    }

    std::vector<std::string> exclusions = load_exclusions(exclusions_path);
    std::ostringstream os;

    if (benchmark) {
        static const uint32_t kOrderedFlags[] = {
            JC_MEM_OP_WORKING_SETS,
            JC_MEM_OP_SYSTEM_CACHE,
            JC_MEM_OP_MODIFIED_LIST,
            JC_MEM_OP_STANDBY_LIST,
            JC_MEM_OP_STANDBY_LOW_PRIORITY,
            JC_MEM_OP_COMBINED_LIST,
            JC_MEM_OP_REGISTRY_CACHE,
            JC_MEM_OP_MODIFIED_FILE_CACHE
        };
        os << "[";
        bool first = true;
        for (uint32_t op : kOrderedFlags) {
            if ((mask & op) == 0) {
                continue;
            }
            jc_memory_clean_ex_result_t res{};
            res.struct_size = sizeof(res);
            res.abi_version = JC_CURRENT_ABI_VERSION;
            jc_status_t st = junkscleaner::platform::execute_platform_memory_operations(
                op, exclusions, false, &res
            );
            if (!first) os << ",";
            first = false;
            write_ex_result_json(os, st, res);
        }
        os << "]";
    } else {
        jc_memory_clean_ex_result_t res{};
        res.struct_size = sizeof(res);
        res.abi_version = JC_CURRENT_ABI_VERSION;
        jc_status_t st = junkscleaner::platform::execute_platform_memory_operations(
            mask, exclusions, trim_own, &res
        );
        write_ex_result_json(os, st, res);
    }

    std::ofstream out{std::filesystem::path(output_path), std::ios::binary | std::ios::trunc};
    if (!out) {
        return 3;
    }
    const std::string payload = os.str();
    out.write(payload.data(), static_cast<std::streamsize>(payload.size()));
    out.flush();
    return 0;
}

#endif // _WIN32
