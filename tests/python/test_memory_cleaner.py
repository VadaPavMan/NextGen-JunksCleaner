"""Tests for MemoryCleanerService, FFI execution, and MemoryPage UI."""

import os
from unittest.mock import MagicMock

from junkscleaner.native.ffi import NativeCore
from junkscleaner.native.types import (
    JcMemoryCleanResult,
    JcMemoryOperationFlags,
    JcSnapshotValidityFlags,
    JcSystemSnapshot,
)
from junkscleaner.services.memory import MemoryCleanerService
from junkscleaner.views.memory_page import MemoryPage
from PySide6.QtWidgets import QApplication

os.environ["QT_QPA_PLATFORM"] = "offscreen"


def test_memory_cleaner_service_elevation(native_core: NativeCore) -> None:
    """Verify that elevation check returns a boolean without throwing."""
    service = MemoryCleanerService(native_core=native_core)
    is_elev = service.is_elevated()
    assert isinstance(is_elev, bool)


def test_memory_cleaner_service_execution(native_core: NativeCore) -> None:
    """Verify end-to-end memory cleaning with appropriate platform target."""
    import platform

    service = MemoryCleanerService(native_core=native_core)
    assert len(service.get_audit_history()) == 0

    op = (
        JcMemoryOperationFlags.WORKING_SETS
        if platform.system() == "Windows"
        else JcMemoryOperationFlags.MODIFIED_LIST
    )
    result = service.clean(op)

    assert isinstance(result, JcMemoryCleanResult)
    assert (result.operations_attempted & op) != 0
    assert result.before_used_bytes > 0
    assert result.after_used_bytes > 0
    assert result.bytes_reclaimed >= 0
    assert isinstance(result.bytes_reclaimed_display, str)

    # Verify audit entry
    history = service.get_audit_history()
    assert len(history) == 1
    assert history[0].result == result
    assert history[0].status in ("Success", "Partial Success", "Failed")


def test_memory_cleaner_mock_service() -> None:
    """Verify service behavior when native core returns partial success."""
    mock_core = MagicMock()
    ops = (
        JcMemoryOperationFlags.WORKING_SETS
        | JcMemoryOperationFlags.STANDBY_LIST
    )
    mock_core.execute_memory_clean.return_value = JcMemoryCleanResult(
        before_used_bytes=8000000000,
        after_used_bytes=7500000000,
        bytes_reclaimed=500000000,
        operations_attempted=ops,
        operations_succeeded=JcMemoryOperationFlags.WORKING_SETS,
        operations_failed=JcMemoryOperationFlags.STANDBY_LIST,
        processes_trimmed=15,
        processes_failed=2,
    )

    service = MemoryCleanerService(native_core=mock_core)
    result = service.clean(
        JcMemoryOperationFlags.WORKING_SETS | JcMemoryOperationFlags.STANDBY_LIST
    )

    assert result.bytes_reclaimed == 500000000
    assert result.operations_succeeded == JcMemoryOperationFlags.WORKING_SETS
    assert result.operations_failed == JcMemoryOperationFlags.STANDBY_LIST

    history = service.get_audit_history()
    assert len(history) == 1
    assert history[0].status == "Partial Success"


def test_memory_page_ui(qapp: QApplication, native_core: NativeCore) -> None:
    """Verify MemoryPage controls, mask calculation, and telemetry updates."""
    service = MemoryCleanerService(native_core=native_core)
    page = MemoryPage(service=service)

    try:
        # WinMemoryCleaner defaults: 7 areas ON (127); Low-Priority Standby OFF
        assert page.cb_working_sets.isChecked() is True
        assert page.cb_system_cache.isChecked() is True
        assert page.cb_modified_list.isChecked() is True
        assert page.cb_standby_list.isChecked() is True
        assert page.cb_combined_list.isChecked() is True
        assert page.cb_registry_cache.isChecked() is True
        assert page.cb_modified_file_cache.isChecked() is True
        assert page.cb_standby_low_priority.isChecked() is False
        assert page.btn_clean.isEnabled() is True
        assert page.result_card.isHidden() is True

        # Selected mask matches WinMemoryCleaner default 7 areas (127)
        mask = page._get_selected_mask()
        assert mask == 127

        # Snapshot update
        snap = JcSystemSnapshot(
            timestamp_ms=1000,
            validity_flags=int(
                JcSnapshotValidityFlags.MEM_TOTAL
                | JcSnapshotValidityFlags.MEM_USED
                | JcSnapshotValidityFlags.MEM_AVAILABLE
                | JcSnapshotValidityFlags.MEM_CACHED
            ),
            cpu_usage_percent=12.5,
            logical_cpu_cores=8,
            physical_cpu_cores=4,
            memory_total_bytes=16 * 1024 * 1024 * 1024,
            memory_used_bytes=8 * 1024 * 1024 * 1024,
            memory_available_bytes=8 * 1024 * 1024 * 1024,
            memory_cached_bytes=4 * 1024 * 1024 * 1024,
            memory_committed_bytes=0,
            memory_commit_limit_bytes=0,
            swap_total_bytes=0,
            swap_used_bytes=0,
            process_count=100,
            thread_count=1000,
            disks=[],
        )

        page.update_snapshot(snap)
        assert page.memory_progress.value() == 50
        assert "In Use:" in page.lbl_used_ram.text()
        assert "Available:" in page.lbl_avail_ram.text()
        assert "System Cache:" in page.lbl_cached_ram.text()

        # Finished result handler
        fake_res = JcMemoryCleanResult(
            before_used_bytes=8 * 1024 * 1024 * 1024,
            after_used_bytes=7 * 1024 * 1024 * 1024,
            bytes_reclaimed=1024 * 1024 * 1024,
            operations_attempted=JcMemoryOperationFlags.WORKING_SETS,
            operations_succeeded=JcMemoryOperationFlags.WORKING_SETS,
            operations_failed=JcMemoryOperationFlags.NONE,
            processes_trimmed=10,
            processes_failed=0,
        )
        page._on_clean_finished(fake_res)
        assert page.result_card.isHidden() is False
        assert "1.00 GB" in page.res_reclaimed_label.text()
        assert "Trimmed: 10" in page.res_processes.text()

        # WinMemoryCleaner & Mem Reduct preset buttons removed from UI
        assert not hasattr(page, "btn_preset_winmem")
        assert not hasattr(page, "btn_preset_memreduct")

        # Test presets, select all, and clear all
        page._select_safe_defaults()
        assert page._get_selected_mask() == int(
            JcMemoryOperationFlags.MODIFIED_LIST
            | JcMemoryOperationFlags.STANDBY_LIST
            | JcMemoryOperationFlags.SYSTEM_CACHE
        )

        page._clear_all_targets()
        assert page._get_selected_mask() == int(JcMemoryOperationFlags.NONE)

        page._select_all_targets()
        all_mask = page._get_selected_mask()
        assert all_mask == 255

    finally:
        page.close()


def test_advanced_memory_flags_definition() -> None:
    """Verify stable C ABI memory operation flag bit values."""
    assert JcMemoryOperationFlags.WORKING_SETS == 1 << 0
    assert JcMemoryOperationFlags.SYSTEM_CACHE == 1 << 1
    assert JcMemoryOperationFlags.STANDBY_LIST == 1 << 2
    assert JcMemoryOperationFlags.MODIFIED_LIST == 1 << 3
    assert JcMemoryOperationFlags.COMBINED_LIST == 1 << 4
    assert JcMemoryOperationFlags.REGISTRY_CACHE == 1 << 5
    assert JcMemoryOperationFlags.MODIFIED_FILE_CACHE == 1 << 6
    assert JcMemoryOperationFlags.STANDBY_LOW_PRIORITY == 1 << 7


def test_advanced_memory_clean_execution(native_core: NativeCore) -> None:
    """Verify multi-target Safe Core execution via native core."""
    import platform

    service = MemoryCleanerService(native_core=native_core)
    if platform.system() == "Windows":
        ops = (
            JcMemoryOperationFlags.WORKING_SETS
            | JcMemoryOperationFlags.MODIFIED_LIST
            | JcMemoryOperationFlags.STANDBY_LIST
            | JcMemoryOperationFlags.SYSTEM_CACHE
        )
    else:
        ops = JcMemoryOperationFlags.MODIFIED_LIST

    res = service.clean(ops)
    assert isinstance(res, JcMemoryCleanResult)
    assert res.before_used_bytes > 0
    assert res.after_used_bytes > 0
    assert (res.operations_attempted & ops) == ops


def test_memory_details_and_detailed_execution(native_core: NativeCore) -> None:
    """Verify jc_get_memory_details and jc_execute_memory_operations via FFI."""
    import platform

    from junkscleaner.native.types import (
        JcMemoryCleanExResult,
        JcMemoryDetailsValidityFlags,
        JcMemoryOpStatus,
    )

    details = native_core.get_memory_details()
    assert details.is_valid(JcMemoryDetailsValidityFlags.PHYS)
    assert details.physical_total_bytes > 0
    assert details.physical_available_bytes > 0
    assert 0 <= details.memory_load_percent <= 100

    op = (
        JcMemoryOperationFlags.WORKING_SETS
        if platform.system() == "Windows"
        else JcMemoryOperationFlags.MODIFIED_LIST
    )
    ex_res = native_core.execute_memory_operations(
        operations_mask=op,
        excluded_processes=["System", "explorer.exe"],
        trim_own_working_set=False,
    )
    assert isinstance(ex_res, JcMemoryCleanExResult)
    assert len(ex_res.op_reports) == 1
    rep = ex_res.op_reports[0]
    assert rep.operation_flag == op
    assert rep.op_status == JcMemoryOpStatus.SUCCESS
    if platform.system() == "Windows":
        assert "foreground/system protected" in rep.message
    assert rep.duration_ms >= 0
    assert len(rep.message) > 0


def test_process_exclusion_list_and_persistence(
    native_core: NativeCore, safe_temp_workspace
) -> None:
    """Verify ProcessExclusionList normalization, deduplication, and config persistence."""
    from junkscleaner.core.config import DEFAULT_EXCLUDED_PROCESSES, ConfigManager
    from junkscleaner.services.memory import ProcessExclusionList

    excl = ProcessExclusionList(["explorer.exe", "EXPLORER", "  "])
    assert len(excl.items()) == 1
    assert excl.add("notepad.exe") is True
    assert excl.add("NOTEPAD") is False  # Stem duplicate
    assert excl.remove("notepad") is True
    assert excl.items() == ["explorer.exe"]

    cfg_path = safe_temp_workspace / "mem_cfg.json"
    cfg_mgr = ConfigManager(config_path=cfg_path)
    service = MemoryCleanerService(native_core=native_core, config_mgr=cfg_mgr)
    # Default exclusions are empty (matching WinMemoryCleaner for MemoryEmptyWorkingSets)
    assert service.get_excluded_processes() == []

    assert service.add_excluded_process("obs64.exe") is True
    assert "obs64.exe" in service.get_excluded_processes()

    reloaded_mgr = ConfigManager(config_path=cfg_path)
    assert "obs64.exe" in (reloaded_mgr.config.memory_excluded_processes or [])

    defaults = service.reset_excluded_processes()
    assert len(defaults) == len(DEFAULT_EXCLUDED_PROCESSES)

    cleared = service.clear_excluded_processes()
    assert cleared == []

    # Verify v1 Safe Core config automatically migrates to v2 WinMemoryCleaner defaults
    import json

    v1_cfg_path = safe_temp_workspace / "legacy_v1_cfg.json"
    v1_cfg_path.write_text(
        json.dumps(
            {
                "version": 1,
                "memory_areas_mask": 14,
                "memory_excluded_processes": list(DEFAULT_EXCLUDED_PROCESSES),
            }
        ),
        encoding="utf-8",
    )
    migrated = ConfigManager(config_path=v1_cfg_path).config
    assert migrated.version == 2
    assert migrated.memory_areas_mask == 127
    assert migrated.memory_excluded_processes == []


def test_memory_benchmark_and_opt_in_ui(
    qapp: QApplication, native_core: NativeCore, safe_temp_workspace
) -> None:
    """Verify BenchmarkRunner, opt-in UI defaults, detailed report rendering, and ActivityPage."""
    import platform

    from junkscleaner.core.config import ConfigManager
    from junkscleaner.services.cleaner import JunkCleanerService
    from junkscleaner.views.activity_page import ActivityPage

    cfg_mgr = ConfigManager(config_path=safe_temp_workspace / "ui_mem_cfg.json")
    service = MemoryCleanerService(native_core=native_core, config_mgr=cfg_mgr)
    page = MemoryPage(service=service, confirm_advanced=True)

    try:
        # WinMemoryCleaner defaults: 7 parity ops ON; Low-Priority Standby OFF
        assert page.cb_working_sets.isChecked() is True
        assert page.cb_system_cache.isChecked() is True
        assert page.cb_modified_list.isChecked() is True
        assert page.cb_standby_list.isChecked() is True
        assert page.cb_combined_list.isChecked() is True
        assert page.cb_registry_cache.isChecked() is True
        assert page.cb_modified_file_cache.isChecked() is True
        assert page.cb_standby_low_priority.isChecked() is False

        # Benchmark a non-elevated operation cleanly
        op = (
            JcMemoryOperationFlags.WORKING_SETS
            if platform.system() == "Windows"
            else JcMemoryOperationFlags.MODIFIED_LIST
        )
        entries = service.run_benchmark(op)
        assert len(entries) == 1
        assert entries[0].operation == op
        page._on_benchmark_finished(entries)
        assert page.benchmark_card.isHidden() is False
        assert page.benchmark_table.rowCount() == 1

        # Detailed clean + ActivityPage integration
        ex_res = service.clean_detailed(op)
        page._on_clean_finished(ex_res)
        assert page.result_card.isHidden() is False
        assert page.report_table.rowCount() == 1

        activity = ActivityPage(
            service=JunkCleanerService(native_core=native_core),
            memory_service=service,
        )
        assert activity.table.rowCount() == 1
        assert activity.table.item(0, 0).text() == "Memory Op"
        activity.close()
    finally:
        page.close()


def test_safe_core_helper_uac_handoff_and_timer_safety(
    native_core: NativeCore, safe_temp_workspace
) -> None:
    """Verify native jc_mem_helper discovery, UAC IPC decoding, retired ops, and timer safety."""
    import json
    import platform
    from pathlib import Path

    from junkscleaner.native.types import JcMemoryOpStatus, JcStatus

    service = MemoryCleanerService(native_core=native_core)
    if platform.system() == "Windows":
        assert service.has_mem_helper() is True

        # Automated timers must strip WORKING_SETS cleanly
        timer_res = service.clean_detailed(
            JcMemoryOperationFlags.WORKING_SETS | JcMemoryOperationFlags.COMBINED_LIST,
            reason="Schedule",
            allow_uac_elevation=False,
        )
        assert (timer_res.operations_attempted & JcMemoryOperationFlags.WORKING_SETS) == 0
        assert (timer_res.operations_attempted & JcMemoryOperationFlags.COMBINED_LIST) != 0

    # Scoped UAC helper IPC round-trip simulation
    fake_out: dict = {
        "is_elevated": True,
        "overall_status": int(JcStatus.OK),
        "total_duration_ms": 12,
        "operations_attempted": int(JcMemoryOperationFlags.STANDBY_LIST),
        "operations_succeeded": int(JcMemoryOperationFlags.STANDBY_LIST),
        "operations_failed": 0,
        "operations_unsupported": 0,
        "before_details": {
            "timestamp_ms": 100,
            "validity_flags": 31,
            "memory_load_percent": 60,
            "page_size_bytes": 4096,
            "physical_total_bytes": 16_000_000_000,
            "physical_available_bytes": 6_400_000_000,
            "standby_bytes": 4_000_000_000,
            "modified_bytes": 200_000_000,
            "free_bytes": 100_000_000,
            "zeroed_bytes": 300_000_000,
        },
        "after_details": {
            "timestamp_ms": 112,
            "validity_flags": 31,
            "memory_load_percent": 60,
            "page_size_bytes": 4096,
            "physical_total_bytes": 16_000_000_000,
            "physical_available_bytes": 10_200_000_000,
            "standby_bytes": 200_000_000,
            "modified_bytes": 50_000_000,
            "free_bytes": 3_900_000_000,
            "zeroed_bytes": 300_000_000,
        },
        "op_reports": [
            {
                "operation_flag": int(JcMemoryOperationFlags.STANDBY_LIST),
                "op_status": int(JcMemoryOpStatus.SUCCESS),
                "native_status": 0,
                "is_ntstatus": True,
                "duration_ms": 12,
                "available_before_bytes": 6_400_000_000,
                "available_after_bytes": 10_200_000_000,
                "available_delta_bytes": 3_800_000_000,
                "items_processed": 1,
                "items_failed": 0,
                "message": "Purge Standby List completed (NTSTATUS 0x00000000)",
            }
        ],
    }

    fake_helper = safe_temp_workspace / "jc_mem_helper.exe"
    fake_helper.write_bytes(b"")
    svc_with_fake = MemoryCleanerService(native_core=native_core, helper_path=fake_helper)

    uac_calls: list[list[str]] = []

    def _mock_run_uac(exe_path: Path, params: list[str], timeout_ms: int = 120000) -> None:
        del exe_path, timeout_ms
        uac_calls.append(list(params))
        out_path = Path(params[params.index("--output-file") + 1])
        # Verify helper IPC temp file is pre-created & readable (fixes OWNER RIGHTS Errno 13)
        assert out_path.is_file()
        assert out_path.parent.exists()
        if "--benchmark" in params:
            out_path.write_text(json.dumps([fake_out]), encoding="utf-8")
        else:
            out_path.write_text(json.dumps(fake_out), encoding="utf-8")

    svc_with_fake._run_elevated_uac_helper = _mock_run_uac  # type: ignore[method-assign]
    uac_res = svc_with_fake._execute_via_uac_helper(
        flags=JcMemoryOperationFlags.STANDBY_LIST,
        exclusions=[],
        trim_own_working_set=False,
    )
    assert uac_res.overall_status == JcStatus.OK
    assert uac_res.after_details.standby_bytes == 200_000_000
    assert uac_res.op_reports[0].op_status == JcMemoryOpStatus.SUCCESS

    # Single UAC invocation handles full --benchmark array if unprivileged on Windows
    if platform.system() == "Windows" and not svc_with_fake.is_elevated():
        uac_calls.clear()
        bench = svc_with_fake.run_benchmark(
            JcMemoryOperationFlags.STANDBY_LIST, allow_uac_elevation=True
        )
        assert len(uac_calls) == 1
        assert "--benchmark" in uac_calls[0]
        assert len(bench) == 1


def test_startup_uac_relaunch_and_loop_guard(monkeypatch) -> None:
    """Verify Windows startup elevation relaunch, loop guard, and UAC decline fallback."""
    import platform
    from pathlib import Path

    from junkscleaner.core import elevation

    if platform.system() != "Windows":
        return

    monkeypatch.delenv("PYTEST_CURRENT_TEST", raising=False)
    monkeypatch.delenv("JC_UAC_ATTEMPTED", raising=False)
    monkeypatch.delenv("JC_SKIP_STARTUP_UAC", raising=False)

    launched: list[tuple[Path, list[str]]] = []

    def _fake_launch(exe_path: Path, params: list[str], **_kwargs) -> bool:
        launched.append((exe_path, list(params)))
        return True

    monkeypatch.setattr(elevation, "launch_elevated", _fake_launch)
    monkeypatch.setattr(elevation, "is_process_elevated", lambda: False)

    # First launch unprivileged triggers relaunch with loop-guard flag
    started, clean = elevation.relaunch_elevated_at_startup(
        argv=["--debug"], main_script=Path("app/junkscleaner/main.py")
    )
    assert started is True
    assert clean == ["--debug"]
    assert len(launched) == 1
    assert "--jc-uac-attempted" in launched[0][1]

    # Relaunched process seeing --jc-uac-attempted must NOT loop even if UAC failed/declined
    launched.clear()
    started2, clean2 = elevation.relaunch_elevated_at_startup(
        argv=["--jc-uac-attempted", "--debug"],
        main_script=Path("app/junkscleaner/main.py"),
    )
    assert started2 is False
    assert clean2 == ["--debug"]
    assert launched == []

    # --no-elevate suppresses UAC prompt cleanly
    monkeypatch.delenv("JC_UAC_ATTEMPTED", raising=False)
    started3, clean3 = elevation.relaunch_elevated_at_startup(
        argv=["--no-elevate", "--flag"], main_script=Path("app/junkscleaner/main.py")
    )
    assert started3 is False
    assert clean3 == ["--flag"]
    assert launched == []

    # Cancelled UAC falls back cleanly to Standard User mode without raising
    def _cancelled_launch(*_args, **_kwargs) -> bool:
        raise PermissionError("cancelled")

    monkeypatch.setattr(elevation, "launch_elevated", _cancelled_launch)
    started4, clean4 = elevation.relaunch_elevated_at_startup(
        argv=[], main_script=Path("app/junkscleaner/main.py")
    )
    assert started4 is False
    assert clean4 == []


def test_auto_optimizer_hotkey_and_ui_persistence(
    qapp: QApplication, native_core: NativeCore, safe_temp_workspace
) -> None:
    """Verify interval/low-memory scheduler, 5m cooldown, hotkey parsing, and MemoryPage config."""
    from junkscleaner.core.config import ConfigManager
    from junkscleaner.services.memory import MemoryAutoOptimizer
    from junkscleaner.workers.memory_worker import parse_hotkey_string

    assert parse_hotkey_string("Ctrl+Shift+M") == (0x4000 | 0x0002 | 0x0004, ord("M"))
    assert parse_hotkey_string("Alt+F5") == (0x4000 | 0x0001, 0x74)
    assert parse_hotkey_string("") is None

    opt = MemoryAutoOptimizer(now=0.0)
    assert opt.evaluate(free_percent=50.0, interval_hours=1, low_free_percent=0, now=100.0) is None
    assert (
        opt.evaluate(free_percent=50.0, interval_hours=1, low_free_percent=0, now=3600.0)
        == "Schedule"
    )
    assert (
        opt.evaluate(free_percent=10.0, interval_hours=0, low_free_percent=20, now=3700.0)
        == "LowMemory"
    )
    assert (
        opt.evaluate(free_percent=10.0, interval_hours=0, low_free_percent=20, now=3800.0) is None
    )
    assert (
        opt.evaluate(free_percent=10.0, interval_hours=0, low_free_percent=20, now=4001.0)
        == "LowMemory"
    )

    cfg_path = safe_temp_workspace / "auto_mem_cfg.json"
    cfg_mgr = ConfigManager(config_path=cfg_path)
    service = MemoryCleanerService(native_core=native_core, config_mgr=cfg_mgr)
    page = MemoryPage(service=service, confirm_advanced=True, config_mgr=cfg_mgr)
    try:
        page.spin_auto_interval.setValue(2)
        page.spin_auto_low_mem.setValue(15)
        page.cb_hotkey_enabled.setChecked(True)

        reloaded_cfg = ConfigManager(config_path=cfg_path).config
        assert reloaded_cfg.memory_auto_interval_hours == 2
        assert reloaded_cfg.memory_auto_low_free_percent == 15
        assert reloaded_cfg.memory_hotkey_enabled is True
    finally:
        page.close()


def test_memreduct_preset_release_own_memory_and_snapshot_preservation(
    qapp: QApplication, native_core: NativeCore, monkeypatch
) -> None:
    """Verify Mem Reduct default preset, GC/working-set self-release, and snapshot integrity."""
    del qapp
    from junkscleaner.native.types import JcMemoryDetails, JcMemoryDetailsValidityFlags
    from junkscleaner.services.memory import MEM_REDUCT_DEFAULT_MASK

    assert (MEM_REDUCT_DEFAULT_MASK & int(JcMemoryOperationFlags.WORKING_SETS)) != 0
    assert (MEM_REDUCT_DEFAULT_MASK & int(JcMemoryOperationFlags.SYSTEM_CACHE)) != 0
    assert (MEM_REDUCT_DEFAULT_MASK & int(JcMemoryOperationFlags.STANDBY_LOW_PRIORITY)) != 0
    assert (MEM_REDUCT_DEFAULT_MASK & int(JcMemoryOperationFlags.COMBINED_LIST)) != 0
    assert (MEM_REDUCT_DEFAULT_MASK & int(JcMemoryOperationFlags.REGISTRY_CACHE)) != 0
    assert (MEM_REDUCT_DEFAULT_MASK & int(JcMemoryOperationFlags.MODIFIED_FILE_CACHE)) != 0
    assert (MEM_REDUCT_DEFAULT_MASK & int(JcMemoryOperationFlags.STANDBY_LIST)) == 0

    release_calls = 0

    def _mock_release_own() -> None:
        nonlocal release_calls
        release_calls += 1

    service = MemoryCleanerService(native_core=native_core)
    monkeypatch.setattr(service, "release_own_memory", _mock_release_own)

    page = MemoryPage(service=service)
    try:
        assert not hasattr(page, "btn_preset_memreduct")
        assert page._get_selected_mask() > 0

        # Apply details with non-zero modified_bytes, then update_snapshot must preserve it
        details = JcMemoryDetails(
            timestamp_ms=100,
            validity_flags=JcMemoryDetailsValidityFlags(31),
            memory_load_percent=50,
            page_size_bytes=4096,
            physical_total_bytes=16_000_000_000,
            physical_available_bytes=8_000_000_000,
            pagefile_total_bytes=20_000_000_000,
            pagefile_available_bytes=12_000_000_000,
            commit_total_bytes=8_000_000_000,
            commit_limit_bytes=20_000_000_000,
            system_cache_bytes=2_000_000_000,
            standby_bytes=3_000_000_000,
            modified_bytes=512_000_000,
            free_bytes=1_000_000_000,
            zeroed_bytes=3_488_000_000,
        )
        page.apply_memory_details(details)
        assert page._last_modified_bytes == 512_000_000

        snap = JcSystemSnapshot(
            timestamp_ms=1000,
            validity_flags=int(
                JcSnapshotValidityFlags.MEM_TOTAL
                | JcSnapshotValidityFlags.MEM_USED
                | JcSnapshotValidityFlags.MEM_AVAILABLE
                | JcSnapshotValidityFlags.MEM_CACHED
            ),
            cpu_usage_percent=10.0,
            logical_cpu_cores=8,
            physical_cpu_cores=4,
            memory_total_bytes=16_000_000_000,
            memory_used_bytes=8_000_000_000,
            memory_available_bytes=8_000_000_000,
            memory_cached_bytes=3_000_000_000,
            memory_committed_bytes=0,
            memory_commit_limit_bytes=0,
            swap_total_bytes=0,
            swap_used_bytes=0,
            process_count=100,
            thread_count=1000,
            disks=[],
        )
        page.update_snapshot(snap)
        assert page._last_modified_bytes == 512_000_000
        assert page.composition_bar._modified == 512_000_000

        # Timer fallback when only WORKING_SETS is checked falls back to safe low-priority + cache
        page._clear_all_targets()
        page.cb_working_sets.setChecked(True)
        started = page.run_background_optimization(reason="Schedule")
        assert started is True
        if page._worker is not None:
            page._worker.wait(5000)
        assert release_calls >= 1
    finally:
        if page._worker is not None and page._worker.isRunning():
            page._worker.wait(3000)
        page.close()
