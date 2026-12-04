"""Windows startup elevation and shared Win32 ShellExecuteExW('runas') helpers."""

import ctypes
import logging
import os
import platform
import subprocess
import sys
from pathlib import Path

logger = logging.getLogger(__name__)

_UAC_ATTEMPTED_FLAG = "--jc-uac-attempted"
_NO_ELEVATE_FLAG = "--no-elevate"


def is_process_elevated() -> bool:
    """Return True when the current process runs as Administrator (Windows) or root (POSIX)."""
    try:
        if platform.system() == "Windows":
            return bool(ctypes.windll.shell32.IsUserAnAdmin())
        return os.geteuid() == 0
    except Exception:
        return False


def launch_elevated(
    exe_path: Path,
    params: list[str],
    working_dir: Path | None = None,
    wait_timeout_ms: int | None = 120000,
    show_cmd: int = 0,
) -> bool:
    """Launch an executable with Windows UAC elevation via ShellExecuteExW('runas')."""
    if platform.system() != "Windows":
        return False

    from ctypes import wintypes

    class SHELLEXECUTEINFOW(ctypes.Structure):
        _fields_ = [
            ("cbSize", wintypes.DWORD),
            ("fMask", ctypes.c_ulong),
            ("hwnd", wintypes.HWND),
            ("lpVerb", wintypes.LPCWSTR),
            ("lpFile", wintypes.LPCWSTR),
            ("lpParameters", wintypes.LPCWSTR),
            ("lpDirectory", wintypes.LPCWSTR),
            ("nShow", ctypes.c_int),
            ("hInstApp", wintypes.HINSTANCE),
            ("lpIDList", ctypes.c_void_p),
            ("lpClass", wintypes.LPCWSTR),
            ("hkeyClass", wintypes.HKEY),
            ("dwHotKey", wintypes.DWORD),
            ("hIconOrMonitor", wintypes.HANDLE),
            ("hProcess", wintypes.HANDLE),
        ]

    shell32 = ctypes.WinDLL("shell32", use_last_error=True)
    kernel32 = ctypes.WinDLL("kernel32", use_last_error=True)
    shell32.ShellExecuteExW.argtypes = [ctypes.POINTER(SHELLEXECUTEINFOW)]
    shell32.ShellExecuteExW.restype = wintypes.BOOL
    kernel32.WaitForSingleObject.argtypes = [wintypes.HANDLE, wintypes.DWORD]
    kernel32.WaitForSingleObject.restype = wintypes.DWORD
    kernel32.CloseHandle.argtypes = [wintypes.HANDLE]
    kernel32.CloseHandle.restype = wintypes.BOOL

    sei = SHELLEXECUTEINFOW()
    sei.cbSize = ctypes.sizeof(SHELLEXECUTEINFOW)
    sei.fMask = 0x00000040 | 0x00000400  # SEE_MASK_NOCLOSEPROCESS | SEE_MASK_FLAG_NO_UI
    sei.lpVerb = "runas"
    sei.lpFile = str(exe_path)
    sei.lpParameters = subprocess.list2cmdline(params) if params else ""
    sei.lpDirectory = str(working_dir or exe_path.parent)
    sei.nShow = show_cmd

    if not shell32.ShellExecuteExW(ctypes.byref(sei)):
        err = ctypes.get_last_error()
        if err == 1223:  # ERROR_CANCELLED
            raise PermissionError("UAC administrator prompt was cancelled by the user.")
        raise RuntimeError(f"Failed to launch elevated process (Win32 error {err}).")

    try:
        if wait_timeout_ms is not None and sei.hProcess:
            wait_res = kernel32.WaitForSingleObject(sei.hProcess, wait_timeout_ms)
            if wait_res != 0:
                raise TimeoutError("Timed out waiting for elevated process.")
    finally:
        if sei.hProcess:
            kernel32.CloseHandle(sei.hProcess)
    return True


def relaunch_elevated_at_startup(
    argv: list[str] | None = None,
    main_script: Path | None = None,
) -> tuple[bool, list[str]]:
    """Request Windows UAC elevation once at app launch if not already Administrator.

    Returns (relaunch_started, sanitized_args_without_internal_flags).
    """
    raw_args = list(sys.argv[1:] if argv is None else argv)
    uac_attempted = _UAC_ATTEMPTED_FLAG in raw_args or os.environ.get("JC_UAC_ATTEMPTED") == "1"
    no_elevate = _NO_ELEVATE_FLAG in raw_args or os.environ.get("JC_SKIP_STARTUP_UAC") == "1"
    clean_args = [a for a in raw_args if a not in (_UAC_ATTEMPTED_FLAG, _NO_ELEVATE_FLAG)]

    if (
        platform.system() != "Windows"
        or no_elevate
        or uac_attempted
        or os.environ.get("PYTEST_CURRENT_TEST")
        or is_process_elevated()
    ):
        return False, clean_args

    child_params = [_UAC_ATTEMPTED_FLAG, *clean_args]
    if getattr(sys, "frozen", False):
        exe = Path(sys.executable)
        params = child_params
    else:
        exe = Path(sys.executable)
        script = (main_script or Path(sys.argv[0])).resolve()
        params = [str(script), *child_params]

    os.environ["JC_UAC_ATTEMPTED"] = "1"
    try:
        started = launch_elevated(
            exe_path=exe,
            params=params,
            working_dir=Path.cwd(),
            wait_timeout_ms=None,
            show_cmd=1,  # SW_SHOWNORMAL
        )
        return started, clean_args
    except PermissionError:
        logger.warning("Startup UAC prompt declined by user; continuing in Standard User mode.")
        return False, clean_args
    except Exception as exc:
        logger.warning("Startup UAC relaunch failed (%s); continuing in Standard User mode.", exc)
        return False, clean_args
