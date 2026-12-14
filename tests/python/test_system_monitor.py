"""Integration tests for native system snapshot and SystemMonitorService."""

import time

from junkscleaner.native.ffi import NativeCore
from junkscleaner.native.types import JcSnapshotValidityFlags, JcSystemSnapshot
from junkscleaner.services.monitor import SystemMonitorService


def test_native_get_system_snapshot(native_core: NativeCore) -> None:
    """Verify that native_core.get_system_snapshot() captures real metrics."""
    snap = native_core.get_system_snapshot()

    assert snap.timestamp_ms > 0
    assert snap.validity_flags != JcSnapshotValidityFlags.NONE

    # CPU assertions
    assert snap.is_valid(JcSnapshotValidityFlags.CPU_CORES)
    assert snap.logical_cpu_cores >= 1
    if snap.is_valid(JcSnapshotValidityFlags.CPU_USAGE):
        assert 0.0 <= snap.cpu_usage_percent <= 100.0
        assert "%" in snap.cpu_usage_display

    # RAM assertions
    assert snap.is_valid(JcSnapshotValidityFlags.MEM_TOTAL)
    assert snap.is_valid(JcSnapshotValidityFlags.MEM_USED)
    assert snap.is_valid(JcSnapshotValidityFlags.MEM_AVAILABLE)
    assert snap.memory_total_bytes > 0
    assert snap.memory_used_bytes > 0
    assert snap.memory_available_bytes > 0
    assert snap.memory_used_percent is not None
    assert 0.0 <= snap.memory_used_percent <= 100.0
    assert "B" in snap.memory_total_display
    assert "B" in snap.memory_used_display

    # Disk assertions
    assert snap.is_valid(JcSnapshotValidityFlags.PRIMARY_DISK)
    assert len(snap.disks) >= 1
    primary_disk = snap.disks[0]
    assert len(primary_disk.mount_point) > 0
    assert primary_disk.total_bytes > 0
    assert primary_disk.free_bytes <= primary_disk.total_bytes
    assert 0.0 <= primary_disk.used_percent <= 100.0
    assert "B" in primary_disk.total_display


def test_snapshot_unavailable_fallback() -> None:
    """Verify that unavailable metrics correctly report 'N/A' without crashing."""
    mock_snap = JcSystemSnapshot(
        timestamp_ms=12345678,
        validity_flags=JcSnapshotValidityFlags.NONE,
        cpu_usage_percent=0.0,
        logical_cpu_cores=0,
        physical_cpu_cores=0,
        memory_total_bytes=0,
        memory_used_bytes=0,
        memory_available_bytes=0,
        memory_cached_bytes=0,
        memory_committed_bytes=0,
        memory_commit_limit_bytes=0,
        swap_total_bytes=0,
        swap_used_bytes=0,
        process_count=0,
        thread_count=0,
        disks=[],
    )

    assert not mock_snap.is_valid(JcSnapshotValidityFlags.CPU_USAGE)
    assert mock_snap.cpu_usage_display == "N/A"
    assert mock_snap.memory_used_percent is None
    assert mock_snap.memory_used_display == "N/A"
    assert mock_snap.memory_total_display == "N/A"
    assert mock_snap.memory_available_display == "N/A"
    assert mock_snap.memory_cached_display == "N/A"


def test_system_monitor_service_sample_now(native_core: NativeCore) -> None:
    """Verify synchronous sampling and subscriber dispatching in SystemMonitorService."""
    service = SystemMonitorService(native_core=native_core, interval_seconds=1.0)
    received_snapshots: list[JcSystemSnapshot] = []

    def on_snapshot(s: JcSystemSnapshot) -> None:
        received_snapshots.append(s)

    service.subscribe(on_snapshot)
    sample = service.sample_now()

    assert len(received_snapshots) == 1
    assert received_snapshots[0] is sample
    assert service.get_latest_snapshot() is sample
    assert len(service.get_history()) == 1

    service.unsubscribe(on_snapshot)
    service.sample_now()
    assert len(received_snapshots) == 1  # Unsubscribed, count unchanged


def test_system_monitor_bounded_history(native_core: NativeCore) -> None:
    """Verify that the history buffer does not exceed max_history_size."""
    service = SystemMonitorService(native_core=native_core, max_history_size=10)

    for _ in range(15):
        service.sample_now()

    history = service.get_history()
    assert len(history) == 10
    service.clear_history()
    assert len(service.get_history()) == 0


def test_system_monitor_background_thread_lifecycle(native_core: NativeCore) -> None:
    """Verify start, pause, resume, and stop semantics of the background polling thread."""
    service = SystemMonitorService(native_core=native_core, interval_seconds=0.2)

    assert not service.is_running
    service.start()
    assert service.is_running
    assert not service.is_paused

    # Wait for at least 2 samples to be captured in background
    time.sleep(0.55)
    history_count = len(service.get_history())
    assert history_count >= 2

    # Pause and ensure no new samples are added
    service.pause()
    assert service.is_paused
    time.sleep(0.35)
    paused_count = len(service.get_history())
    assert paused_count == history_count

    # Resume and verify polling continues
    service.resume()
    assert not service.is_paused
    time.sleep(0.45)
    assert len(service.get_history()) > paused_count

    # Stop service
    service.stop()
    assert not service.is_running


def test_hardware_info_telemetry_and_activity_store(
    native_core: NativeCore, safe_temp_workspace
) -> None:
    """Verify jc_get_hardware_info, jc_get_device_telemetry, and ActivityHistoryStore."""
    from datetime import UTC, datetime, timedelta

    from junkscleaner.native.types import (
        JcDeviceTelemetryValidityFlags,
        format_rate,
    )
    from junkscleaner.services.activity_store import ActivityHistoryStore

    hw = native_core.get_hardware_info()
    assert hw.cpu_logical_threads >= 1
    assert hw.total_memory_bytes > 0
    assert len(hw.device_name) > 0
    assert len(hw.cpu_name) > 0
    assert len(hw.os_display) > 0

    tel = native_core.get_device_telemetry()
    if tel.is_valid(JcDeviceTelemetryValidityFlags.GPU):
        assert 0.0 <= tel.gpu_usage_percent <= 100.0
    assert format_rate(0) == "0 B/s"
    assert format_rate(2048) == "2.0 KB/s"

    store_path = safe_temp_workspace / "activity.json"
    store = ActivityHistoryStore(store_path=store_path, persist=True)
    now = datetime(2026, 12, 4, 12, 0, tzinfo=UTC)
    store.append(
        category="cleanup",
        bytes_reclaimed=500 * 1024 * 1024,
        operation_count=1,
        timestamp_iso=now.isoformat(),
    )
    store.append(
        category="memory",
        bytes_reclaimed=1024 * 1024 * 1024,
        operation_count=2,
        timestamp_iso=(now - timedelta(days=2)).isoformat(),
    )
    store.append(
        category="cleanup",
        bytes_reclaimed=256 * 1024 * 1024,
        operation_count=1,
        timestamp_iso=(now - timedelta(days=40)).isoformat(),
    )

    reloaded = ActivityHistoryStore(store_path=store_path, persist=True)
    series_7, bytes_7, ops_7 = reloaded.aggregate_daily(days=7, category="all", now=now)
    assert len(series_7) == 7
    assert ops_7 == 3
    assert bytes_7 == (500 + 1024) * 1024 * 1024

    _, bytes_clean_90, ops_clean_90 = reloaded.aggregate_daily(
        days=90, category="cleanup", now=now
    )
    assert ops_clean_90 == 2
    assert bytes_clean_90 == (500 + 256) * 1024 * 1024
