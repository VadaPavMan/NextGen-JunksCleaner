"""Background QThread workers and Windows global hotkey controller for memory optimization."""

import ctypes
import platform

from PySide6.QtCore import QAbstractNativeEventFilter, QObject, QThread, Signal

from junkscleaner.native.types import JcMemoryOperationFlags
from junkscleaner.services.memory import MemoryCleanerService

WM_HOTKEY = 0x0312
_MOD_ALT = 0x0001
_MOD_CONTROL = 0x0002
_MOD_SHIFT = 0x0004
_MOD_WIN = 0x0008
_MOD_NOREPEAT = 0x4000


def parse_hotkey_string(hotkey: str) -> tuple[int, int] | None:
    """Parse a shortcut string such as 'Ctrl+Shift+M' into Win32 (modifiers, vk)."""
    if not hotkey or not hotkey.strip():
        return None
    parts = [p.strip().upper() for p in hotkey.split("+") if p.strip()]
    if not parts:
        return None

    mods = 0
    vk: int | None = None
    for part in parts:
        if part in ("CTRL", "CONTROL"):
            mods |= _MOD_CONTROL
        elif part == "SHIFT":
            mods |= _MOD_SHIFT
        elif part == "ALT":
            mods |= _MOD_ALT
        elif part in ("WIN", "META", "SUPER"):
            mods |= _MOD_WIN
        elif len(part) == 1 and ("A" <= part <= "Z" or "0" <= part <= "9"):
            vk = ord(part)
        elif part.startswith("F") and part[1:].isdigit():
            fnum = int(part[1:])
            if 1 <= fnum <= 12:
                vk = 0x70 + (fnum - 1)

    if vk is None:
        return None
    return mods | _MOD_NOREPEAT, vk


class GlobalHotkeyFilter(QAbstractNativeEventFilter):
    """Qt native event filter dispatching Windows WM_HOTKEY notifications."""

    def __init__(self, hotkey_id: int, callback) -> None:
        super().__init__()
        self._hotkey_id = hotkey_id
        self._callback = callback

    def nativeEventFilter(self, event_type, message):
        if platform.system() != "Windows":
            return False, 0
        if bytes(event_type) == b"windows_generic_MSG" and message is not None:
            try:
                from ctypes import wintypes

                msg = wintypes.MSG.from_address(int(message))
                if msg.message == WM_HOTKEY and msg.wParam == self._hotkey_id:
                    self._callback()
                    return True, 0
            except Exception:
                pass
        return False, 0


class GlobalHotkeyController(QObject):
    """Registers and unregisters a single Windows global hotkey for memory optimization."""

    triggered = Signal()

    def __init__(self, qapp, parent=None) -> None:
        super().__init__(parent)
        self._qapp = qapp
        self._hotkey_id = 0x4A43  # 'JC'
        self._registered = False
        self._filter = GlobalHotkeyFilter(self._hotkey_id, self.triggered.emit)

    def register(self, hotkey: str) -> bool:
        """Register the specified Windows hotkey string cleanly."""
        self.unregister()
        if platform.system() != "Windows":
            return False
        parsed = parse_hotkey_string(hotkey)
        if parsed is None:
            return False
        mods, vk = parsed
        try:
            ok = bool(ctypes.windll.user32.RegisterHotKey(None, self._hotkey_id, mods, vk))
        except Exception:
            return False
        if ok:
            self._registered = True
            if self._qapp is not None:
                self._qapp.installNativeEventFilter(self._filter)
        return ok

    def unregister(self) -> None:
        """Unregister the active global hotkey if registered."""
        if self._qapp is not None and self._registered:
            try:
                self._qapp.removeNativeEventFilter(self._filter)
            except Exception:
                pass
        if platform.system() == "Windows" and self._registered:
            try:
                ctypes.windll.user32.UnregisterHotKey(None, self._hotkey_id)
            except Exception:
                pass
        self._registered = False


class MemoryCleanWorker(QThread):
    """Worker thread running memory management operations asynchronously."""

    clean_started = Signal()
    clean_finished = Signal(object)  # JcMemoryCleanExResult or JcMemoryCleanResult
    clean_failed = Signal(str)

    def __init__(
        self,
        service: MemoryCleanerService,
        operations: JcMemoryOperationFlags | int,
        excluded_processes: list[str] | None = None,
        trim_own_working_set: bool | None = None,
        allow_uac_elevation: bool = False,
        reason: str = "Manual",
        parent=None,
    ) -> None:
        super().__init__(parent)
        self.service = service
        self.operations = operations
        self.excluded_processes = excluded_processes
        self.trim_own_working_set = trim_own_working_set
        self.allow_uac_elevation = allow_uac_elevation
        self.reason = reason

    def run(self) -> None:
        self.clean_started.emit()
        try:
            result = self.service.clean_detailed(
                self.operations,
                excluded_processes=self.excluded_processes,
                trim_own_working_set=self.trim_own_working_set,
                allow_uac_elevation=self.allow_uac_elevation,
                reason=self.reason,
            )
            self.clean_finished.emit(result)
        except Exception as e:
            self.clean_failed.emit(str(e))


class MemoryBenchmarkWorker(QThread):
    """Worker thread running independent per-operation memory benchmarks."""

    benchmark_started = Signal()
    benchmark_finished = Signal(object)  # list[MemoryBenchmarkEntry]
    benchmark_failed = Signal(str)

    def __init__(
        self,
        service: MemoryCleanerService,
        operations: JcMemoryOperationFlags | int,
        excluded_processes: list[str] | None = None,
        allow_uac_elevation: bool = False,
        parent=None,
    ) -> None:
        super().__init__(parent)
        self.service = service
        self.operations = operations
        self.excluded_processes = excluded_processes
        self.allow_uac_elevation = allow_uac_elevation

    def run(self) -> None:
        self.benchmark_started.emit()
        try:
            entries = self.service.run_benchmark(
                self.operations,
                excluded_processes=self.excluded_processes,
                allow_uac_elevation=self.allow_uac_elevation,
            )
            self.benchmark_finished.emit(entries)
        except Exception as e:
            self.benchmark_failed.emit(str(e))
