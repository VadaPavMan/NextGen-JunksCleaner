"""Persistent application configuration management."""

import json
import logging
from dataclasses import asdict, dataclass
from pathlib import Path
from typing import Any

logger = logging.getLogger(__name__)


DEFAULT_EXCLUDED_PROCESSES: list[str] = [
    "Idle",
    "System",
    "Registry",
    "smss.exe",
    "csrss.exe",
    "wininit.exe",
    "services.exe",
    "lsass.exe",
    "winlogon.exe",
    "Memory Compression",
    "dwm.exe",
    "fontdrvhost.exe",
]

# Full 7-area WinMemoryCleaner default mask:
# WORKING_SETS (1) | SYSTEM_CACHE (2) | STANDBY_LIST (4) | MODIFIED_LIST (8)
# | COMBINED_LIST (16) | REGISTRY_CACHE (32) | MODIFIED_FILE_CACHE (64)
WIN_MEMORY_CLEANER_DEFAULT_MASK: int = 127
_LEGACY_SAFE_CORE_MASK: int = 14


@dataclass
class AppConfig:
    """User preferences and application state configuration."""

    version: int = 2
    theme: str = "dark"  # "dark" or "light"
    monitoring_interval_seconds: float = 2.0
    confirm_before_clean: bool = True
    confirm_before_memory_clean: bool = True
    max_history_records: int = 100
    memory_excluded_processes: list[str] | None = None
    memory_areas_mask: int = WIN_MEMORY_CLEANER_DEFAULT_MASK
    memory_auto_interval_hours: int = 0  # 0 = disabled (opt-in hours)
    memory_auto_low_free_percent: int = 0  # 0 = disabled (opt-in free RAM % threshold)
    memory_hotkey_enabled: bool = False
    memory_hotkey: str = "Ctrl+Shift+M"
    memory_trim_own_working_set: bool = True

    def __post_init__(self) -> None:
        if self.memory_excluded_processes is None:
            # Empty exclusion list matches WinMemoryCleaner (triggers MemoryEmptyWorkingSets)
            self.memory_excluded_processes = []

    def to_dict(self) -> dict[str, Any]:
        return asdict(self)

    @classmethod
    def from_dict(cls, data: dict[str, Any]) -> "AppConfig":
        raw_version = int(data.get("version", 1))
        raw_exclusions = data.get("memory_excluded_processes")
        if isinstance(raw_exclusions, list):
            exclusions = [str(item).strip() for item in raw_exclusions if str(item).strip()]
        else:
            exclusions = []

        areas_mask = max(
            0, int(data.get("memory_areas_mask", WIN_MEMORY_CLEANER_DEFAULT_MASK))
        )

        # Migrate v1 Safe Core defaults cleanly to WinMemoryCleaner v2 parity defaults
        if raw_version < 2:
            if areas_mask == _LEGACY_SAFE_CORE_MASK:
                areas_mask = WIN_MEMORY_CLEANER_DEFAULT_MASK
            default_keys = {name.strip().lower() for name in DEFAULT_EXCLUDED_PROCESSES}
            loaded_keys = {name.strip().lower() for name in exclusions}
            if loaded_keys == default_keys:
                exclusions = []

        interval_hrs = max(0, min(168, int(data.get("memory_auto_interval_hours", 0))))
        low_pct = max(0, min(99, int(data.get("memory_auto_low_free_percent", 0))))

        return cls(
            version=2,
            theme=str(data.get("theme", "dark")),
            monitoring_interval_seconds=float(data.get("monitoring_interval_seconds", 2.0)),
            confirm_before_clean=bool(data.get("confirm_before_clean", True)),
            confirm_before_memory_clean=bool(data.get("confirm_before_memory_clean", True)),
            max_history_records=int(data.get("max_history_records", 100)),
            memory_excluded_processes=exclusions,
            memory_areas_mask=areas_mask,
            memory_auto_interval_hours=interval_hrs,
            memory_auto_low_free_percent=low_pct,
            memory_hotkey_enabled=bool(data.get("memory_hotkey_enabled", False)),
            memory_hotkey=str(data.get("memory_hotkey", "Ctrl+Shift+M")).strip()
            or "Ctrl+Shift+M",
            memory_trim_own_working_set=bool(data.get("memory_trim_own_working_set", True)),
        )


def get_default_config_path() -> Path:
    """Return standard user config file path."""
    import sys

    if sys.platform == "win32":
        import os

        base = Path(os.environ.get("LOCALAPPDATA", Path.home() / "AppData" / "Local"))
    else:
        import os

        base = Path(os.environ.get("XDG_CONFIG_HOME", Path.home() / ".config"))

    config_dir = base / "JunksCleaner"
    config_dir.mkdir(parents=True, exist_ok=True)
    return config_dir / "config.json"


class ConfigManager:
    """Thread-safe configuration loader and saver."""

    def __init__(self, config_path: Path | None = None) -> None:
        self.config_path = config_path or get_default_config_path()
        self.config = self.load()

    def load(self) -> AppConfig:
        """Load configuration from disk with corrupt-file fallback."""
        if not self.config_path.exists():
            return AppConfig()

        try:
            with open(self.config_path, encoding="utf-8") as f:
                data = json.load(f)
            return AppConfig.from_dict(data)
        except Exception as e:
            logger.warning(
                "Failed to load config from %s: %s; using defaults.", self.config_path, e
            )
            return AppConfig()

    def save(self) -> bool:
        """Save current configuration to disk."""
        try:
            self.config_path.parent.mkdir(parents=True, exist_ok=True)
            with open(self.config_path, "w", encoding="utf-8") as f:
                json.dump(self.config.to_dict(), f, indent=2)
            return True
        except Exception as e:
            logger.error("Failed to save config to %s: %s", self.config_path, e)
            return False
