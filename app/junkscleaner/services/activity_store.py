"""Privacy-minimal persistent activity history store for Overview trend charts."""

import json
import os
import threading
from dataclasses import asdict, dataclass
from datetime import UTC, datetime, timedelta
from pathlib import Path
from typing import Any


def get_default_activity_path() -> Path:
    """Return platform-standard user path for anonymized activity history."""
    if os.name == "nt":
        base = Path(os.environ.get("LOCALAPPDATA", Path.home() / "AppData" / "Local"))
    else:
        base = Path(os.environ.get("XDG_CONFIG_HOME", Path.home() / ".config"))
    return base / "JunksCleaner" / "activity_history.json"


@dataclass(frozen=True)
class ActivityRecord:
    """Single maintenance summary record without sensitive file paths."""

    timestamp_iso: str
    category: str  # "cleanup" | "memory" | "uninstaller"
    bytes_reclaimed: int
    operation_count: int = 1
    status: str = "Success"


class ActivityHistoryStore:
    """Thread-safe local JSON store powering Overview cleanup/memory activity charts."""

    MAX_RECORDS = 500

    def __init__(self, store_path: Path | None = None, persist: bool | None = None) -> None:
        if store_path is not None:
            self._path = Path(store_path)
            self._persist = True if persist is None else persist
        else:
            self._path = get_default_activity_path()
            # Avoid polluting developer disk during automated pytest runs
            in_pytest = bool(os.environ.get("PYTEST_CURRENT_TEST"))
            self._persist = (not in_pytest) if persist is None else persist

        self._lock = threading.Lock()
        self._records: list[ActivityRecord] = self._load()

    def _load(self) -> list[ActivityRecord]:
        if not self._persist or not self._path.is_file():
            return []
        try:
            raw = json.loads(self._path.read_text(encoding="utf-8"))
            if not isinstance(raw, list):
                return []
            items: list[ActivityRecord] = []
            for entry in raw[-self.MAX_RECORDS :]:
                if not isinstance(entry, dict):
                    continue
                items.append(
                    ActivityRecord(
                        timestamp_iso=str(entry.get("timestamp_iso", "")),
                        category=str(entry.get("category", "cleanup")),
                        bytes_reclaimed=max(0, int(entry.get("bytes_reclaimed", 0))),
                        operation_count=max(1, int(entry.get("operation_count", 1))),
                        status=str(entry.get("status", "Success")),
                    )
                )
            return items
        except Exception:
            return []

    def _save(self) -> None:
        if not self._persist:
            return
        try:
            self._path.parent.mkdir(parents=True, exist_ok=True)
            payload = [asdict(r) for r in self._records[-self.MAX_RECORDS :]]
            self._path.write_text(json.dumps(payload, indent=2), encoding="utf-8")
        except Exception:
            pass

    def append(
        self,
        category: str,
        bytes_reclaimed: int,
        operation_count: int = 1,
        status: str = "Success",
        timestamp_iso: str | None = None,
    ) -> ActivityRecord:
        """Append a maintenance record and persist cleanly."""
        rec = ActivityRecord(
            timestamp_iso=timestamp_iso or datetime.now(UTC).isoformat(),
            category=category,
            bytes_reclaimed=max(0, int(bytes_reclaimed)),
            operation_count=max(1, int(operation_count)),
            status=status,
        )
        with self._lock:
            self._records.append(rec)
            if len(self._records) > self.MAX_RECORDS:
                self._records = self._records[-self.MAX_RECORDS :]
            self._save()
        return rec

    def get_records(self) -> list[ActivityRecord]:
        with self._lock:
            return list(self._records)

    def clear(self) -> None:
        with self._lock:
            self._records.clear()
            self._save()

    def aggregate_daily(
        self,
        days: int = 30,
        category: str = "all",
        now: datetime | None = None,
    ) -> tuple[list[tuple[str, int]], int, int]:
        """Return ((day_label, bytes) list covering `days`, total_bytes, operation_count)."""
        days = max(1, days)
        ref_now = (now or datetime.now(UTC)).astimezone(UTC)
        end_date = ref_now.date()
        start_date = end_date - timedelta(days=days - 1)

        buckets: dict[Any, int] = {start_date + timedelta(days=i): 0 for i in range(days)}
        total_bytes = 0
        op_count = 0

        with self._lock:
            records = list(self._records)

        for rec in records:
            if category != "all" and rec.category != category:
                continue
            try:
                ts = datetime.fromisoformat(rec.timestamp_iso)
                if ts.tzinfo is None:
                    ts = ts.replace(tzinfo=UTC)
                d = ts.astimezone(UTC).date()
            except Exception:
                continue
            if start_date <= d <= end_date:
                buckets[d] += rec.bytes_reclaimed
                total_bytes += rec.bytes_reclaimed
                op_count += rec.operation_count

        series = [(d.strftime("%b %d").replace(" 0", " "), buckets[d]) for d in sorted(buckets)]
        return series, total_bytes, op_count


_default_store_lock = threading.Lock()
_default_store: ActivityHistoryStore | None = None


def get_default_activity_store() -> ActivityHistoryStore:
    """Return process-wide shared ActivityHistoryStore instance."""
    global _default_store
    with _default_store_lock:
        if _default_store is None:
            _default_store = ActivityHistoryStore()
        return _default_store
