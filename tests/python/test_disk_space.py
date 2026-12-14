"""Safety and end-to-end tests for Disk Space backend (Deep, Large File, Duplicate, Analysis)."""

import os
import platform
from pathlib import Path

import pytest
from junkscleaner.native.ffi import NativeCore
from junkscleaner.native.types import JcCapabilityFlags, JcDeleteMode
from junkscleaner.services.cleaner import ConfirmationRequiredError
from junkscleaner.services.disk_space import (
    AllDuplicateCopiesSelectedError,
    DiskSpaceService,
    DuplicateSelectionModel,
    LargeFileSelectionModel,
)
from junkscleaner.workers.disk_space_worker import (
    DeepScanWorker,
    DiskSpaceAnalysisWorker,
    DuplicateScanWorker,
    LargeFileScanWorker,
)
from PySide6.QtWidgets import QApplication


def test_disk_space_capabilities_and_catalog(native_core: NativeCore) -> None:
    """Verify native capabilities, fixed volume listing, and Deep Cleanup catalog."""
    caps = native_core.get_capabilities()
    assert caps.supported_capabilities & JcCapabilityFlags.STORAGE_ANALYZER
    assert caps.supported_capabilities & JcCapabilityFlags.DEEP_CLEANUP
    assert caps.supported_capabilities & JcCapabilityFlags.LARGE_FILE_SCAN
    assert caps.supported_capabilities & JcCapabilityFlags.DUPLICATE_SCAN

    service = DiskSpaceService(native_core=native_core)
    volumes = service.list_volumes()
    assert len(volumes) >= 1
    assert any(v.total_bytes > 0 and v.mount_point for v in volumes)

    targets = service.get_deep_targets()
    ids = {t.target_id for t in targets}
    assert "user_temp" in ids
    assert "browser_cache" in ids
    assert "recycle_bin" in ids


def test_deep_cleanup_service_flow(native_core: NativeCore, safe_temp_workspace: Path) -> None:
    """Verify Deep Cleanup scan -> preview deselection -> confirmation gate -> delete."""
    deep_root = safe_temp_workspace / "deep_sandbox"
    (deep_root / "sub").mkdir(parents=True)
    f1 = deep_root / "old_junk.tmp"
    f2 = deep_root / "sub" / "trace.log"
    f_db = deep_root / "active.db"
    f1.write_bytes(b"A" * 512)
    f2.write_bytes(b"B" * 1024)
    f_db.write_bytes(b"SQLITE_DB")

    service = DiskSpaceService(native_core=native_core)
    scan_res = service.scan_deep_cleanup(test_root_override=str(deep_root))
    assert len(scan_res.items) == 2
    assert scan_res.total_estimated_bytes == 1536

    # Deselect f2
    selected = service.create_deep_preview(scan_res, deselected_paths={str(f2)})
    assert len(selected) == 1
    assert selected[0].full_path == str(f1)

    with pytest.raises(ConfirmationRequiredError):
        service.execute_deep_cleanup(
            items=selected,
            confirmed=False,
            is_dry_run=False,
            test_root_override=str(deep_root),
        )

    dry = service.execute_deep_cleanup(
        items=selected,
        confirmed=True,
        is_dry_run=True,
        test_root_override=str(deep_root),
    )
    assert dry.deleted_count == 1
    assert f1.exists()

    real = service.execute_deep_cleanup(
        items=selected,
        confirmed=True,
        delete_mode=JcDeleteMode.PERMANENT,
        is_dry_run=False,
        test_root_override=str(deep_root),
    )
    assert real.deleted_count == 1
    assert real.actual_bytes_deleted == 512
    assert not f1.exists()
    assert f2.exists()
    assert f_db.exists()


def test_large_file_manual_selection_and_trash(
    native_core: NativeCore, safe_temp_workspace: Path
) -> None:
    """Verify Large File scan, manual keep/delete selection, confirmation, Trash & TOCTOU."""
    scan_dir = safe_temp_workspace / "large_files"
    trash_dir = safe_temp_workspace / "trash_sandbox"
    scan_dir.mkdir(parents=True)
    trash_dir.mkdir(parents=True)

    f_keep = scan_dir / "keep_video.mp4"
    f_del = scan_dir / "delete_installer.iso"
    f_small = scan_dir / "tiny.txt"
    f_keep.write_bytes(b"K" * 4000)
    f_del.write_bytes(b"D" * 6000)
    f_small.write_bytes(b"S" * 100)

    service = DiskSpaceService(native_core=native_core)
    scan_res = service.scan_large_files(roots=[str(scan_dir)], min_size_bytes=2000, max_results=50)
    assert scan_res.total_matched_count == 2
    assert [it.file_name for it in scan_res.items] == ["delete_installer.iso", "keep_video.mp4"]

    # Manual selection defaults ALL large files to KEEP
    sel = LargeFileSelectionModel(scan_res.items)
    assert sel.selected_count() == 0
    assert sel.selected_bytes() == 0

    sel.mark_delete(str(f_del))
    assert sel.selected_count() == 1
    assert sel.selected_bytes() == 6000

    with pytest.raises(ConfirmationRequiredError):
        service.execute_large_file_cleanup(
            items=sel.selected_items(),
            confirmed=False,
            test_trash_dir_override=str(trash_dir),
        )

    # Modify f_keep on disk to verify TOCTOU rejects mutated metadata
    mutated_item = sel.kept_items()[0]
    f_keep.write_bytes(b"K" * 4500)
    toctou_rep = service.execute_large_file_cleanup(
        items=[mutated_item],
        confirmed=True,
        delete_mode=JcDeleteMode.TRASH,
        allowed_roots=[str(scan_dir)],
        test_trash_dir_override=str(trash_dir),
    )
    assert toctou_rep.deleted_count == 0
    assert toctou_rep.skipped_count == 1
    assert f_keep.exists()

    # Trash selected f_del cleanly
    rep = service.execute_large_file_cleanup(
        items=sel.selected_items(),
        confirmed=True,
        delete_mode=JcDeleteMode.TRASH,
        allowed_roots=[str(scan_dir)],
        test_trash_dir_override=str(trash_dir),
    )
    assert rep.deleted_count == 1
    assert rep.actual_bytes_deleted == 6000
    assert not f_del.exists()
    assert f_keep.exists()
    assert any(trash_dir.iterdir())


def test_duplicate_cleanup_manual_selection_and_keep_guard(
    native_core: NativeCore, safe_temp_workspace: Path
) -> None:
    """Verify Duplicate Finder grouping, manual keep/delete choices, and keep-one safeguard."""
    dup_dir = safe_temp_workspace / "dup_scan"
    trash_dir = safe_temp_workspace / "dup_trash"
    (dup_dir / "folder_a").mkdir(parents=True)
    (dup_dir / "folder_b").mkdir(parents=True)
    trash_dir.mkdir(parents=True)

    c1 = dup_dir / "photo_orig.jpg"
    c2 = dup_dir / "folder_a" / "photo_copy1.jpg"
    c3 = dup_dir / "folder_b" / "photo_copy2.jpg"
    payload = b"JPEG_DUPLICATE_PAYLOAD_" * 300  # ~6900 bytes

    for idx, p in enumerate((c1, c2, c3)):
        p.write_bytes(payload)
        os.utime(p, (1_700_000_000 + idx * 100, 1_700_000_000 + idx * 100))

    service = DiskSpaceService(native_core=native_core)
    dres = service.scan_duplicate_files(roots=[str(dup_dir)], min_size_bytes=1000)
    assert dres.total_duplicate_groups == 1
    assert len(dres.items) == 3

    model = DuplicateSelectionModel(dres)
    assert len(model.groups) == 1
    gid = model.groups[0].group_id

    # Mark ALL copies for deletion -> must block with AllDuplicateCopiesSelectedError
    for it in dres.items:
        model.mark_delete(it.full_path)
    assert model.groups_deleting_all_copies() == [gid]

    with pytest.raises(AllDuplicateCopiesSelectedError):
        service.execute_duplicate_cleanup(
            selection=model,
            confirmed=True,
            delete_mode=JcDeleteMode.TRASH,
            allowed_roots=[str(dup_dir)],
            test_trash_dir_override=str(trash_dir),
        )

    # User manually chooses to keep c2 instead of c1, deleting c1 and c3
    model.set_group_keep_only(gid, str(c2))
    assert not model.is_marked_delete(str(c2))
    assert model.is_marked_delete(str(c1))
    assert model.is_marked_delete(str(c3))
    assert model.groups_deleting_all_copies() == []

    rep = service.execute_duplicate_cleanup(
        selection=model,
        confirmed=True,
        delete_mode=JcDeleteMode.TRASH,
        allowed_roots=[str(dup_dir)],
        test_trash_dir_override=str(trash_dir),
    )
    assert rep.deleted_count == 2
    assert c2.exists()
    assert not c1.exists()
    assert not c3.exists()

    # Check OS-protected target rejected in path cleanup regardless
    os_target = (
        r"C:\Windows\System32\kernel32.dll"
        if platform.system() == "Windows"
        else "/bin/sh"
    )
    model_bad = DuplicateSelectionModel([])
    bad_rep = service._native_core.execute_path_cleanup(
        items=[],
        is_dry_run=True,
    )
    assert bad_rep.deleted_count == 0
    assert model_bad.selected_bytes() == 0
    # Direct path guard via Large File wrapper
    from junkscleaner.native.types import JcLargeFileItem

    os_item = JcLargeFileItem(
        full_path=os_target,
        file_name="kernel32.dll",
        parent_dir="System32",
        extension=".dll",
        category="Apps & Installers",
        is_locked=False,
        size_bytes=0,
        last_modified_ms=0,
        last_accessed_ms=0,
        is_read_only=False,
    )
    os_rep = service.execute_large_file_cleanup(
        items=[os_item],
        confirmed=True,
        delete_mode=JcDeleteMode.TRASH,
        test_trash_dir_override=str(trash_dir),
    )
    assert os_rep.deleted_count == 0
    assert os_rep.skipped_count == 1


def test_disk_space_analysis_and_workers(
    qapp: QApplication, native_core: NativeCore, safe_temp_workspace: Path
) -> None:
    """Verify Disk Space Analysis rollup & QThread worker instantiation/execution."""
    ana_dir = safe_temp_workspace / "ana"
    (ana_dir / "media").mkdir(parents=True)
    (ana_dir / "media" / "clip.mkv").write_bytes(b"M" * 3000)
    (ana_dir / "readme.pdf").write_bytes(b"P" * 1000)

    service = DiskSpaceService(native_core=native_core)
    res = service.analyze_disk_space(root_path=str(ana_dir), max_depth=2)
    assert res.total_scanned_bytes == 4000
    assert res.total_files_scanned == 2
    assert any(n.name == "media" and n.size_bytes == 3000 for n in res.nodes)
    assert any(c.category == "Videos" and c.size_bytes == 3000 for c in res.categories)

    # Smoke test synchronous worker execution
    w_ana = DiskSpaceAnalysisWorker(service=service, root_path=str(ana_dir), max_depth=2)
    ana_results = []
    w_ana.finished_analysis.connect(ana_results.append)
    w_ana.run()
    qapp.processEvents()
    assert len(ana_results) == 1
    assert ana_results[0].total_scanned_bytes == 4000

    w_deep = DeepScanWorker(service=service)
    w_large = LargeFileScanWorker(service=service, roots=[str(ana_dir)], min_size_bytes=500)
    w_dup = DuplicateScanWorker(service=service, roots=[str(ana_dir)], min_size_bytes=500)
    assert w_deep is not None
    large_res = []
    w_large.finished_scan.connect(large_res.append)
    w_large.run()
    qapp.processEvents()
    assert len(large_res) == 1
    assert len(large_res[0].items) == 2

    dup_res = []
    w_dup.finished_scan.connect(dup_res.append)
    w_dup.run()
    qapp.processEvents()
    assert len(dup_res) == 1


def test_selection_models_o1_counters_and_guards() -> None:
    """Verify LargeFileSelectionModel and DuplicateSelectionModel incremental counters."""
    from junkscleaner.native.types import JcDuplicateItem, JcLargeFileItem

    lf = [
        JcLargeFileItem("C:/t/a.bin", "a.bin", "C:/t", "bin", "Other", False, 1000, 1, 1, False),
        JcLargeFileItem("C:/t/b.bin", "b.bin", "C:/t", "bin", "Other", False, 2500, 2, 2, False),
    ]
    lfm = LargeFileSelectionModel(lf)
    assert lfm.total_count == 2
    assert lfm.selected_count() == 0
    assert lfm.selected_bytes() == 0

    # Idempotent duplicate mark_delete / mark_keep never double-count bytes
    lfm.mark_delete("C:/t/a.bin")
    lfm.mark_delete("C:/t/a.bin")
    assert lfm.selected_count() == 1
    assert lfm.selected_bytes() == 1000
    assert lfm.toggle("C:/t/b.bin") is True
    assert lfm.selected_bytes() == 3500
    assert lfm.toggle("C:/t/a.bin") is False
    assert lfm.selected_count() == 1
    assert lfm.selected_bytes() == 2500
    lfm.clear_all()
    assert lfm.selected_count() == 0
    assert lfm.selected_bytes() == 0

    dups = [
        JcDuplicateItem(
            "C:/t/g1_1.dat", "g1_1.dat", "C:/t", "a" * 64, "Other", 400, 10, 1, 2, True, False
        ),
        JcDuplicateItem(
            "C:/t/g1_2.dat", "g1_2.dat", "C:/t", "a" * 64, "Other", 400, 20, 1, 2, False, False
        ),
        JcDuplicateItem(
            "C:/t/g2_1.dat", "g2_1.dat", "C:/t", "b" * 64, "Other", 900, 30, 2, 2, True, False
        ),
        JcDuplicateItem(
            "C:/t/g2_2.dat", "g2_2.dat", "C:/t", "b" * 64, "Other", 900, 40, 2, 2, False, False
        ),
    ]
    dm = DuplicateSelectionModel(dups, auto_select_suggested=True)
    assert dm.total_group_count == 2
    assert dm.selected_count() == 2
    assert dm.selected_bytes() == 1300
    assert dm.groups_deleting_all_copies() == []

    dm.mark_delete("C:/t/g1_1.dat")
    assert dm.selected_bytes() == 1700
    assert dm.groups_deleting_all_copies() == [1]

    dm.set_group_keep_only(1, "C:/t/g1_1.dat")
    assert dm.groups_deleting_all_copies() == []
    assert dm.selected_count() == 2
    assert dm.selected_bytes() == 1300
    dm.clear_all()
    assert dm.selected_count() == 0
    assert dm.selected_bytes() == 0

