#if defined(_WIN32)

#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#ifndef COBJMACROS
#define COBJMACROS
#endif

#include <windows.h>
#include <roapi.h>
#include <sddl.h>
#include <winstring.h>
#include <windows.system.h>
#include <windows.foundation.h>
#include <windows.foundation.collections.h>
#include <windows.storage.h>
#include <windows.applicationmodel.h>
#include <windows.management.deployment.h>

#include <stdio.h>
#include <wchar.h>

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

typedef HRESULT(WINAPI* pfn_RoInitialize)(RO_INIT_TYPE);
typedef void(WINAPI* pfn_RoUninitialize)(void);
typedef HRESULT(WINAPI* pfn_RoActivateInstance)(HSTRING, IInspectable**);
typedef HRESULT(WINAPI* pfn_WindowsCreateString)(PCNZWCH, UINT32, HSTRING*);
typedef HRESULT(WINAPI* pfn_WindowsDeleteString)(HSTRING);
typedef PCWSTR(WINAPI* pfn_WindowsGetStringRawBuffer)(HSTRING, UINT32*);

typedef struct jc_combase_fn_s {
    HMODULE mod;
    pfn_RoInitialize ro_init;
    pfn_RoUninitialize ro_uninit;
    pfn_RoActivateInstance ro_activate;
    pfn_WindowsCreateString win_create_str;
    pfn_WindowsDeleteString win_delete_str;
    pfn_WindowsGetStringRawBuffer win_get_raw;
} jc_combase_fn_t;

static const IID kIID_IAsyncInfo =
    {0x00000036, 0x0000, 0x0000, {0xc0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46}};
static const IID kIID_IPackageManager =
    {0x9a7d4b65, 0x5e8f, 0x4fc7, {0xa2, 0xe5, 0x7f, 0x69, 0x25, 0xcb, 0x8b, 0x53}};
static const IID kIID_IPackage2 =
    {0xa6612fb6, 0x7688, 0x4ace, {0x95, 0xfb, 0x35, 0x95, 0x38, 0xe7, 0xaa, 0x01}};
static const IID kIID_IStorageItem =
    {0x4207a996, 0xca2f, 0x42f7, {0xbd, 0xe8, 0x8b, 0x10, 0x45, 0x7a, 0x7f, 0x30}};

#if defined(_MSC_VER) && !defined(__MINGW32__)
typedef __FIAsyncOperationWithProgress_2_Windows__CManagement__CDeployment__CDeploymentResult_Windows__CManagement__CDeployment__CDeploymentProgress
    jc_appx_remove_op_t;
#else
typedef __FIAsyncOperationWithProgress_2_Windows__CManagement__CDeployment__CDeploymentResult_DeploymentProgress
    jc_appx_remove_op_t;
#endif

static int load_combase(jc_combase_fn_t* api) {
    memset(api, 0, sizeof(*api));
    api->mod = LoadLibraryW(L"combase.dll");
    if (!api->mod) return 0;
#if defined(__GNUC__)
#pragma GCC diagnostic push
#pragma GCC diagnostic ignored "-Wcast-function-type"
#endif
    api->ro_init = (pfn_RoInitialize)GetProcAddress(api->mod, "RoInitialize");
    api->ro_uninit = (pfn_RoUninitialize)GetProcAddress(api->mod, "RoUninitialize");
    api->ro_activate = (pfn_RoActivateInstance)GetProcAddress(api->mod, "RoActivateInstance");
    api->win_create_str = (pfn_WindowsCreateString)GetProcAddress(api->mod, "WindowsCreateString");
    api->win_delete_str = (pfn_WindowsDeleteString)GetProcAddress(api->mod, "WindowsDeleteString");
    api->win_get_raw = (pfn_WindowsGetStringRawBuffer)GetProcAddress(api->mod, "WindowsGetStringRawBuffer");
#if defined(__GNUC__)
#pragma GCC diagnostic pop
#endif
    return api->ro_init && api->ro_uninit && api->ro_activate &&
           api->win_create_str && api->win_delete_str && api->win_get_raw;
}

static const wchar_t* hstr_ptr(const jc_combase_fn_t* api, HSTRING h) {
    if (!h) return L"";
    UINT32 len = 0;
    const wchar_t* p = api->win_get_raw(h, &len);
    return (p && len > 0) ? p : L"";
}

void jc_win_enum_appx_packages(const wchar_t* user_sid, jc_appx_enum_cb_t cb, void* ctx) {
    if (!cb) return;
    jc_combase_fn_t api;
    if (!load_combase(&api)) return;

    HRESULT ro_hr = api.ro_init(RO_INIT_MULTITHREADED);
    int need_uninit = SUCCEEDED(ro_hr);
    if (FAILED(ro_hr) && ro_hr != RPC_E_CHANGED_MODE) {
        FreeLibrary(api.mod);
        return;
    }

    const wchar_t* kPkgMgr = L"Windows.Management.Deployment.PackageManager";
    HSTRING cls_name = NULL;
    if (SUCCEEDED(api.win_create_str(kPkgMgr, (UINT32)wcslen(kPkgMgr), &cls_name))) {
        IInspectable* insp = NULL;
        if (SUCCEEDED(api.ro_activate(cls_name, &insp)) && insp) {
            __x_ABI_CWindows_CManagement_CDeployment_CIPackageManager* pm = NULL;
            if (SUCCEEDED(insp->lpVtbl->QueryInterface(
                    insp, &kIID_IPackageManager,
                    (void**)&pm)) && pm) {
                __FIIterable_1_Windows__CApplicationModel__CPackage* iterable = NULL;
                HRESULT hr_find = E_FAIL;
                if (user_sid && user_sid[0] != L'\0') {
                    HSTRING h_sid = NULL;
                    if (SUCCEEDED(api.win_create_str(user_sid, (UINT32)wcslen(user_sid), &h_sid))) {
                        hr_find = __x_ABI_CWindows_CManagement_CDeployment_CIPackageManager_FindPackagesByUserSecurityId(
                            pm, h_sid, &iterable);
                        api.win_delete_str(h_sid);
                    }
                }
                if (FAILED(hr_find)) {
                    hr_find = __x_ABI_CWindows_CManagement_CDeployment_CIPackageManager_FindPackages(
                        pm, &iterable);
                }

                if (SUCCEEDED(hr_find) && iterable) {
                    __FIIterator_1_Windows__CApplicationModel__CPackage* it = NULL;
                    if (SUCCEEDED(iterable->lpVtbl->First(iterable, &it)) && it) {
                        boolean has_cur = FALSE;
                        it->lpVtbl->get_HasCurrent(it, &has_cur);
                        while (has_cur) {
                            __x_ABI_CWindows_CApplicationModel_CIPackage* pkg = NULL;
                            if (SUCCEEDED(it->lpVtbl->get_Current(it, &pkg)) && pkg) {
                                boolean is_fw = FALSE;
                                __x_ABI_CWindows_CApplicationModel_CIPackage_get_IsFramework(pkg, &is_fw);

                                __x_ABI_CWindows_CApplicationModel_CIPackageId* pid = NULL;
                                HSTRING h_full = NULL;
                                HSTRING h_name = NULL;
                                HSTRING h_pub = NULL;
                                struct __x_ABI_CWindows_CApplicationModel_CPackageVersion ver;
                                memset(&ver, 0, sizeof(ver));
                                if (SUCCEEDED(__x_ABI_CWindows_CApplicationModel_CIPackage_get_Id(pkg, &pid)) && pid) {
                                    __x_ABI_CWindows_CApplicationModel_CIPackageId_get_FullName(pid, &h_full);
                                    __x_ABI_CWindows_CApplicationModel_CIPackageId_get_Name(pid, &h_name);
                                    __x_ABI_CWindows_CApplicationModel_CIPackageId_get_Publisher(pid, &h_pub);
                                    __x_ABI_CWindows_CApplicationModel_CIPackageId_get_Version(pid, &ver);
                                }

                                HSTRING h_loc = NULL;
                                __x_ABI_CWindows_CStorage_CIStorageFolder* sf = NULL;
                                if (SUCCEEDED(__x_ABI_CWindows_CApplicationModel_CIPackage_get_InstalledLocation(pkg, &sf)) && sf) {
                                    __x_ABI_CWindows_CStorage_CIStorageItem* si = NULL;
                                    if (SUCCEEDED(sf->lpVtbl->QueryInterface(
                                            sf, &kIID_IStorageItem,
                                            (void**)&si)) && si) {
                                        __x_ABI_CWindows_CStorage_CIStorageItem_get_Path(si, &h_loc);
                                        si->lpVtbl->Release(si);
                                    }
                                    sf->lpVtbl->Release(sf);
                                }

                                HSTRING h_dname = NULL;
                                HSTRING h_pub_disp = NULL;
                                HSTRING h_logo = NULL;
                                __x_ABI_CWindows_CApplicationModel_CIPackage2* pkg2 = NULL;
                                if (SUCCEEDED(pkg->lpVtbl->QueryInterface(
                                        pkg, &kIID_IPackage2,
                                        (void**)&pkg2)) && pkg2) {
                                    __x_ABI_CWindows_CApplicationModel_CIPackage2_get_DisplayName(pkg2, &h_dname);
                                    __x_ABI_CWindows_CApplicationModel_CIPackage2_get_PublisherDisplayName(pkg2, &h_pub_disp);
                                    __x_ABI_CWindows_CFoundation_CIUriRuntimeClass* uri = NULL;
                                    if (SUCCEEDED(__x_ABI_CWindows_CApplicationModel_CIPackage2_get_Logo(pkg2, &uri)) && uri) {
                                        __x_ABI_CWindows_CFoundation_CIUriRuntimeClass_get_Path(uri, &h_logo);
                                        uri->lpVtbl->Release(uri);
                                    }
                                    pkg2->lpVtbl->Release(pkg2);
                                }

                                wchar_t ver_buf[64];
                                swprintf(ver_buf, 64, L"%u.%u.%u.%u",
                                         (unsigned)ver.Major, (unsigned)ver.Minor,
                                         (unsigned)ver.Build, (unsigned)ver.Revision);

                                cb(ctx,
                                   hstr_ptr(&api, h_full),
                                   hstr_ptr(&api, h_name),
                                   hstr_ptr(&api, h_dname),
                                   hstr_ptr(&api, h_pub_disp),
                                   hstr_ptr(&api, h_loc),
                                   hstr_ptr(&api, h_logo),
                                   ver_buf,
                                   is_fw ? 1 : 0);

                                if (h_full) api.win_delete_str(h_full);
                                if (h_name) api.win_delete_str(h_name);
                                if (h_pub) api.win_delete_str(h_pub);
                                if (h_loc) api.win_delete_str(h_loc);
                                if (h_dname) api.win_delete_str(h_dname);
                                if (h_pub_disp) api.win_delete_str(h_pub_disp);
                                if (h_logo) api.win_delete_str(h_logo);
                                if (pid) pid->lpVtbl->Release(pid);
                                pkg->lpVtbl->Release(pkg);
                            }
                            has_cur = FALSE;
                            it->lpVtbl->MoveNext(it, &has_cur);
                        }
                        it->lpVtbl->Release(it);
                    }
                    iterable->lpVtbl->Release(iterable);
                }
                pm->lpVtbl->Release(pm);
            }
            insp->lpVtbl->Release(insp);
        }
        api.win_delete_str(cls_name);
    }

    if (need_uninit) api.ro_uninit();
    FreeLibrary(api.mod);
}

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
) {
    /* Return codes: 0 = OK, 1 = CANCELLED, 2 = PERM_DENIED, 3 = UNSUPPORTED, 4 = IO_ERROR */
    if (!package_full_name || package_full_name[0] == L'\0') return 4;
    jc_combase_fn_t api;
    if (!load_combase(&api)) {
        wcsncpy(out_msg_buf, L"WinRT combase runtime unavailable.", out_msg_cap - 1);
        return 3;
    }

    HRESULT ro_hr = api.ro_init(RO_INIT_MULTITHREADED);
    int need_uninit = SUCCEEDED(ro_hr);
    if (FAILED(ro_hr) && ro_hr != RPC_E_CHANGED_MODE) {
        FreeLibrary(api.mod);
        return 4;
    }

    int rc = 4;
    wcsncpy(out_msg_buf, L"Failed to invoke Store package removal.", out_msg_cap - 1);

    const wchar_t* kPkgMgr = L"Windows.Management.Deployment.PackageManager";
    HSTRING cls_name = NULL;
    HSTRING pkg_hstr = NULL;
    if (SUCCEEDED(api.win_create_str(kPkgMgr, (UINT32)wcslen(kPkgMgr), &cls_name)) &&
        SUCCEEDED(api.win_create_str(package_full_name, (UINT32)wcslen(package_full_name), &pkg_hstr))) {
        IInspectable* insp = NULL;
        if (SUCCEEDED(api.ro_activate(cls_name, &insp)) && insp) {
            __x_ABI_CWindows_CManagement_CDeployment_CIPackageManager* pm = NULL;
            if (SUCCEEDED(insp->lpVtbl->QueryInterface(
                    insp, &kIID_IPackageManager,
                    (void**)&pm)) && pm) {
                jc_appx_remove_op_t* op = NULL;
                if (SUCCEEDED(__x_ABI_CWindows_CManagement_CDeployment_CIPackageManager_RemovePackageAsync(
                        pm, pkg_hstr, &op)) && op) {
                    *out_launched = 1;
                    IAsyncInfo* ainfo = NULL;
                    if (SUCCEEDED(op->lpVtbl->QueryInterface(
                            op, &kIID_IAsyncInfo, (void**)&ainfo)) && ainfo) {
                        ULONGLONG t0 = GetTickCount64();
                        ULONGLONG wait_limit = timeout_ms > 0 ? (ULONGLONG)timeout_ms : 120000ULL;
                        AsyncStatus ast = Started;
                        for (;;) {
                            if (cancel_token && *cancel_token != 0) {
                                ainfo->lpVtbl->Cancel(ainfo);
                                *out_cancelled = 1;
                                rc = 1;
                                wcsncpy(out_msg_buf, L"Store app removal cancelled.", out_msg_cap - 1);
                                break;
                            }
                            if ((GetTickCount64() - t0) >= wait_limit) {
                                *out_timed_out = 1;
                                rc = 4;
                                wcsncpy(out_msg_buf, L"Timed out waiting for Store app removal.", out_msg_cap - 1);
                                break;
                            }
                            if (FAILED(ainfo->lpVtbl->get_Status(ainfo, &ast)) || ast != Started) {
                                break;
                            }
                            Sleep(60);
                        }

                        if (ast == Completed) {
                            __x_ABI_CWindows_CManagement_CDeployment_CIDeploymentResult* dres = NULL;
                            if (SUCCEEDED(op->lpVtbl->GetResults(op, &dres)) && dres) {
                                HRESULT ext = S_OK;
                                __x_ABI_CWindows_CManagement_CDeployment_CIDeploymentResult_get_ExtendedErrorCode(dres, &ext);
                                *out_exited = 1;
                                *out_exit_code = (int)ext;
                                if (SUCCEEDED(ext)) {
                                    rc = 0;
                                    wcsncpy(out_msg_buf, L"Store app removed cleanly.", out_msg_cap - 1);
                                } else {
                                    HSTRING herr = NULL;
                                    __x_ABI_CWindows_CManagement_CDeployment_CIDeploymentResult_get_ErrorText(dres, &herr);
                                    const wchar_t* et = hstr_ptr(&api, herr);
                                    wcsncpy(out_msg_buf, et[0] ? et : L"Store package removal returned error.", out_msg_cap - 1);
                                    if (herr) api.win_delete_str(herr);
                                    rc = (ext == E_ACCESSDENIED) ? 2 : 4;
                                }
                                dres->lpVtbl->Release(dres);
                            }
                        } else if (ast == Error) {
                            HRESULT ec_hr = E_FAIL;
                            ainfo->lpVtbl->get_ErrorCode(ainfo, &ec_hr);
                            *out_exited = 1;
                            *out_exit_code = (int)ec_hr;
                            rc = (ec_hr == E_ACCESSDENIED) ? 2 : 4;
                            wcsncpy(out_msg_buf, L"Store deployment error.", out_msg_cap - 1);
                        }
                        ainfo->lpVtbl->Release(ainfo);
                    }
                    op->lpVtbl->Release(op);
                }
                pm->lpVtbl->Release(pm);
            }
            insp->lpVtbl->Release(insp);
        }
    }
    if (pkg_hstr) api.win_delete_str(pkg_hstr);
    if (cls_name) api.win_delete_str(cls_name);
    if (need_uninit) api.ro_uninit();
    FreeLibrary(api.mod);
    return rc;
}

#endif
