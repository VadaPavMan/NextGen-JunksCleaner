"""Tests for the clean-room Application Uninstaller & Leftover Scanner."""

import platform
import shutil
from pathlib import Path
from unittest.mock import MagicMock

import pytest
from junkscleaner.native.ffi import JcNativeError, NativeCore, get_native_core
from junkscleaner.native.types import (
    JcAppHive,
    JcAppInstallerType,
    JcCapabilityFlags,
    JcInstalledApp,
    JcLeftoverCategory,
    JcLeftoverItem,
    JcLeftoverScanResult,
    JcRegHive,
    JcRegistryLeftoverItem,
    JcRegistryScanResult,
    JcStatus,
)
from junkscleaner.services.cleaner import ConfirmationRequiredError
from junkscleaner.services.uninstaller import UninstallerService
from junkscleaner.views.uninstaller_page import UninstallerPage
from PySide6.QtCore import Qt
from PySide6.QtGui import QImage
from PySide6.QtWidgets import QApplication


@pytest.fixture(scope="module")
def native_core() -> NativeCore:
    return get_native_core()


@pytest.fixture(scope="module")
def qapp() -> QApplication:
    app = QApplication.instance()
    if app is None:
        app = QApplication([])
    return app


@pytest.fixture
def isolated_workspace(tmp_path: Path):
    base = tmp_path / "uninst_sandbox"
    base.mkdir(parents=True, exist_ok=True)
    yield base
    shutil.rmtree(base, ignore_errors=True)


def test_capability_flag_reported(native_core: NativeCore) -> None:
    """Windows native core advertises APP_UNINSTALLER; Linux marks it unsupported."""
    caps = native_core.get_capabilities()
    if platform.system() == "Windows":
        assert caps.supports(JcCapabilityFlags.APP_UNINSTALLER)
    else:
        assert not caps.supports(JcCapabilityFlags.APP_UNINSTALLER)
        with pytest.raises(JcNativeError) as exc_info:
            native_core.list_installed_apps()
        assert exc_info.value.status == JcStatus.ERROR_UNSUPPORTED


@pytest.mark.skipif(platform.system() != "Windows", reason="Windows-only uninstaller backend")
def test_fixture_app_enumeration_and_safety(
    native_core: NativeCore, isolated_workspace: Path
) -> None:
    """Fixture enumeration filters SystemComponents and unsafe System32 locations."""
    fixtures = isolated_workspace / "fixtures"
    app_dir = isolated_workspace / "Apps" / "WidgetPro"
    fixtures.mkdir()
    app_dir.mkdir(parents=True)
    (app_dir / "widget.exe").write_bytes(b"MZ" + b"\x00" * 100)

    (fixtures / "widget32.app").write_text(
        "DisplayName=Widget Pro\n"
        "Publisher=Acme Labs\n"
        "DisplayVersion=1.2\n"
        "Hive=HKLM32\n"
        'UninstallString="C:\\Missing\\uninst.exe" /S\n',
        encoding="utf-8",
    )
    (fixtures / "widget64.app").write_text(
        "DisplayName=Widget Pro\n"
        "Publisher=Acme Labs\n"
        "DisplayVersion=1.2\n"
        "Hive=HKLM64\n"
        f"InstallLocation={app_dir}\n"
        'UninstallString="C:\\Missing\\uninst.exe" /S\n'
        'QuietUninstallString="C:\\Missing\\uninst.exe" /S\n',
        encoding="utf-8",
    )
    (fixtures / "widget_v2.app").write_text(
        "DisplayName=Widget Pro\n"
        "Publisher=Acme Labs\n"
        "DisplayVersion=2.0\n"
        "Hive=HKLM64\n"
        'UninstallString="C:\\Missing\\uninst_v2.exe" /S\n',
        encoding="utf-8",
    )
    (fixtures / "broken.app").write_text(
        "DisplayName=Broken Orphan App\n"
        "Publisher=OldVendor\n"
        "DisplayVersion=0.8\n"
        "Hive=HKCU\n",
        encoding="utf-8",
    )
    (fixtures / "hidden.app").write_text(
        "DisplayName=System Runtime\n"
        "SystemComponent=1\n"
        "UninstallString=msiexec /X{00000000-0000-0000-0000-000000000000}\n",
        encoding="utf-8",
    )
    (fixtures / "badloc.app").write_text(
        "DisplayName=Unsafe Loc App\n"
        "Publisher=Vendor\n"
        "InstallLocation=C:\\Windows\\System32\n"
        "UninstallString=msiexec /X{AAAAAAAA-BBBB-CCCC-DDDD-EEEEEEEEEEEE}\n",
        encoding="utf-8",
    )

    service = UninstallerService(native_core=native_core)
    res = service.list_apps(
        include_system_components=False,
        calculate_missing_sizes=True,
        test_root_override=str(fixtures),
    )
    assert len(res.apps) == 4

    widget_versions = {a.display_version: a for a in res.apps if a.display_name == "Widget Pro"}
    assert set(widget_versions.keys()) == {"1.2", "2.0"}
    assert widget_versions["1.2"].hive == JcAppHive.HKLM_64
    assert widget_versions["1.2"].estimated_size_bytes == 102

    by_name = {a.display_name: a for a in res.apps}
    assert by_name["Unsafe Loc App"].install_location == ""
    assert by_name["Unsafe Loc App"].product_code == "{AAAAAAAA-BBBB-CCCC-DDDD-EEEEEEEEEEEE}"
    assert by_name["Broken Orphan App"].can_uninstall is False


@pytest.mark.skipif(platform.system() != "Windows", reason="Windows-only uninstaller backend")
def test_leftover_scan_requires_confirmation_and_cleans_safely(
    native_core: NativeCore, isolated_workspace: Path
) -> None:
    """Verify preview-first leftover cleanup, ConfirmationRequiredError, and unrelated safety."""
    install_dir = isolated_workspace / "ProgramRoot" / "DemoSuite"
    search_root = isolated_workspace / "AppDataTest"
    leftover_dir = search_root / "DemoSuite"
    unrelated_dir = search_root / "KeepSuite"
    install_dir.mkdir(parents=True)
    leftover_dir.mkdir(parents=True)
    unrelated_dir.mkdir(parents=True)

    f1 = install_dir / "main.bin"
    f2 = leftover_dir / "settings.cfg"
    keep = unrelated_dir / "important.dat"
    f1.write_bytes(b"a" * 32)
    f2.write_bytes(b"b" * 18)
    keep.write_bytes(b"c" * 64)

    service = UninstallerService(native_core=native_core)
    app = JcInstalledApp(
        app_id="TEST\\DemoSuite",
        display_name="DemoSuite",
        publisher="DemoVendor",
        display_version="2.0",
        install_date="20260101",
        install_location=str(install_dir),
        uninstall_string="C:\\Windows\\System32\\where.exe /Q cmd.exe",
        quiet_uninstall_string="",
        estimated_size_bytes=50,
        installer_type=JcAppInstallerType.WIN32,
        hive=JcAppHive.HKLM_64,
        is_windows_installer=False,
        has_quiet_uninstall=False,
    )

    scan = service.scan_leftovers(app, test_roots_override=str(search_root))
    assert len(scan.items) == 2
    assert scan.total_estimated_bytes == 50

    with pytest.raises(ConfirmationRequiredError):
        service.clean_leftovers(scan.items, confirmed=False, is_dry_run=False)

    dry_rep = service.clean_leftovers(scan.items, confirmed=False, is_dry_run=True)
    assert dry_rep.deleted_count == 2
    assert f1.exists() and f2.exists()

    clean_rep = service.clean_leftovers(scan.items, confirmed=True, is_dry_run=False)
    assert clean_rep.deleted_count == 2
    assert clean_rep.actual_bytes_deleted == 50
    assert not f1.exists() and not f2.exists()
    assert keep.exists()
    assert len(service.get_audit_history()) == 2


def test_uninstaller_page_ui_states(qapp: QApplication, native_core: NativeCore) -> None:
    """Verify UninstallerPage filtering, selection buttons, and leftover summary updates."""
    service = UninstallerService(native_core=native_core)
    page = UninstallerPage(service=service)

    apps = [
        JcInstalledApp(
            app_id="HKLM64\\Alpha",
            display_name="Alpha Editor",
            publisher="Alpha Corp",
            display_version="3.1",
            install_date="",
            install_location="C:\\Program Files\\Alpha Editor",
            uninstall_string="C:\\Program Files\\Alpha Editor\\uninst.exe",
            quiet_uninstall_string="",
            estimated_size_bytes=2048,
            installer_type=JcAppInstallerType.NSIS,
            hive=JcAppHive.HKLM_64,
            is_windows_installer=False,
            has_quiet_uninstall=False,
        ),
        JcInstalledApp(
            app_id="HKCU\\Beta",
            display_name="Beta Player",
            publisher="Beta Media",
            display_version="1.0",
            install_date="",
            install_location="C:\\Users\\Test\\AppData\\Local\\Programs\\Beta",
            uninstall_string="msiexec /X{0000}",
            quiet_uninstall_string="",
            estimated_size_bytes=4096,
            installer_type=JcAppInstallerType.MSI,
            hive=JcAppHive.HKCU,
            is_windows_installer=True,
            has_quiet_uninstall=False,
        ),
    ]

    page._on_apps_loaded(MagicMock(apps=apps))
    assert page.app_table.rowCount() == 2
    assert not page.uninstall_btn.isEnabled()

    page.app_table.selectRow(0)
    assert page.uninstall_btn.isEnabled()
    assert page.scan_leftovers_btn.isEnabled()

    page.search_input.setText("Beta")
    assert page.app_table.rowCount() == 1

    # Leftover review view state
    lo_scan = JcLeftoverScanResult(
        total_estimated_bytes=1536,
        was_cancelled=False,
        items=[
            JcLeftoverItem(
                full_path="C:\\Temp\\App\\a.log",
                approved_root="C:\\Temp\\App",
                size_bytes=1024,
                category=JcLeftoverCategory.INSTALL_DIR,
                is_locked=False,
            ),
            JcLeftoverItem(
                full_path="C:\\Temp\\App\\b.tmp",
                approved_root="C:\\Temp\\App",
                size_bytes=512,
                category=JcLeftoverCategory.APPDATA_LOCAL,
                is_locked=False,
            ),
        ],
    )
    page._active_app = apps[0]
    page._on_leftover_scan_finished(lo_scan)
    assert page.leftover_table.rowCount() == 2
    assert "2 items selected" in page.lo_summary_label.text()

    page._deselect_all_leftovers()
    assert "0 items selected" in page.lo_summary_label.text()
    assert not page.lo_delete_btn.isEnabled()

    page._select_all_leftovers()
    assert page.leftover_table.item(0, 0).checkState() == Qt.Checked
    assert page.lo_delete_btn.isEnabled()


@pytest.mark.skipif(platform.system() != "Windows", reason="Windows-only uninstaller backend")
def test_app_icon_extraction_and_ui_enrichment(
    qapp: QApplication, native_core: NativeCore
) -> None:
    """Verify native 32x32 icon extraction caching, sorting fidelity, and icon display."""
    service = UninstallerService(native_core=native_core)
    icon_src = "C:\\Windows\\System32\\shell32.dll,0"
    icon = service.extract_app_icon(icon_src)
    assert icon.has_icon
    assert icon.width == 32 and icon.height == 32
    assert len(icon.rgba_pixels) == 4096
    assert service.extract_app_icon(icon_src) is icon

    page = UninstallerPage(service=service)
    try:
        app_small = JcInstalledApp(
            app_id="HKLM64\\SmallApp",
            display_name="Zebra Utility",
            publisher="Zebra",
            display_version="1.0",
            install_date="",
            install_location="",
            uninstall_string="where /Q cmd.exe",
            quiet_uninstall_string="",
            estimated_size_bytes=512,
            installer_type=JcAppInstallerType.WIN32,
            hive=JcAppHive.HKLM_64,
            is_windows_installer=False,
            has_quiet_uninstall=False,
            icon_source="",
        )
        app_large = JcInstalledApp(
            app_id="HKLM64\\ShellApp",
            display_name="Alpha Shell Tool",
            publisher="System",
            display_version="2.0",
            install_date="",
            install_location="",
            uninstall_string="where /Q cmd.exe",
            quiet_uninstall_string="",
            estimated_size_bytes=8192,
            installer_type=JcAppInstallerType.WIN32,
            hive=JcAppHive.HKLM_64,
            is_windows_installer=False,
            has_quiet_uninstall=False,
            icon_source=icon_src,
        )

        page._on_apps_loaded(MagicMock(apps=[app_small, app_large]))
        page._stop_enrichment()
        page._on_icons_batch({icon_src: icon})
        assert icon_src in page._qicons_by_source

        # Sort by Size descending -> largest (8192 / Alpha Shell Tool) must be row 0
        page.app_table.sortItems(3, Qt.DescendingOrder)
        assert page.app_table.item(0, 0).text() == "Alpha Shell Tool"
        assert not page.app_table.item(0, 0).icon().isNull()

        page.app_table.selectRow(0)
        selected = page._get_selected_app()
        assert selected is not None and selected.app_id == "HKLM64\\ShellApp"
    finally:
        page.shutdown()


@pytest.mark.skipif(platform.system() != "Windows", reason="Windows-only uninstaller backend")
def test_registry_leftover_scan_confirmation_and_cleanup(
    native_core: NativeCore, isolated_workspace: Path
) -> None:
    """Verify isolated registry leftover scan, confirmation gate, dry-run, and cleanup."""
    reg_root = isolated_workspace / "RegSandbox"
    (reg_root / "DemoVendor" / "DemoSuite" / "Config").mkdir(parents=True)
    (reg_root / "DemoSuite" / "Cache").mkdir(parents=True)
    (reg_root / "Uninstall" / "DemoSuite").mkdir(parents=True)
    (reg_root / "OtherVendor" / "KeepSuite").mkdir(parents=True)

    service = UninstallerService(native_core=native_core)
    app = JcInstalledApp(
        app_id="HKCU\\DemoSuite",
        display_name="DemoSuite",
        publisher="DemoVendor",
        display_version="1.0",
        install_date="",
        install_location="",
        uninstall_string="",
        quiet_uninstall_string="",
        estimated_size_bytes=0,
        installer_type=JcAppInstallerType.WIN32,
        hive=JcAppHive.HKCU,
        is_windows_installer=False,
        has_quiet_uninstall=False,
        can_uninstall=False,
    )

    reg_scan = service.scan_registry_leftovers(
        app,
        is_force_removal=True,
        test_reg_root_override=str(reg_root),
    )
    assert len(reg_scan.items) == 3
    assert all("OtherVendor" not in item.key_path for item in reg_scan.items)

    with pytest.raises(ConfirmationRequiredError):
        service.clean_registry_leftovers(
            reg_scan.items,
            confirmed=False,
            is_dry_run=False,
            test_reg_root_override=str(reg_root),
        )

    dry_rep = service.clean_registry_leftovers(
        reg_scan.items,
        confirmed=False,
        is_dry_run=True,
        test_reg_root_override=str(reg_root),
    )
    assert dry_rep.deleted_count == 3
    assert (reg_root / "DemoVendor" / "DemoSuite").exists()

    clean_rep = service.clean_registry_leftovers(
        reg_scan.items,
        confirmed=True,
        is_dry_run=False,
        test_reg_root_override=str(reg_root),
    )
    assert clean_rep.deleted_count == 3
    assert clean_rep.failed_count == 0
    assert not (reg_root / "DemoVendor" / "DemoSuite").exists()
    assert not (reg_root / "DemoSuite").exists()
    assert not (reg_root / "Uninstall" / "DemoSuite").exists()
    assert (reg_root / "OtherVendor" / "KeepSuite").exists()


def test_force_remove_and_store_app_ui_states(
    qapp: QApplication, native_core: NativeCore, isolated_workspace: Path
) -> None:
    """Verify Store PNG icon loading, Force Remove availability, and unified leftover table."""
    png_path = isolated_workspace / "store_logo.png"
    img = QImage(32, 32, QImage.Format_RGBA8888)
    img.fill(0xFF3388FF)
    assert img.save(str(png_path), "PNG")

    service = UninstallerService(native_core=native_core)
    page = UninstallerPage(service=service)
    try:
        store_app = JcInstalledApp(
            app_id="APPX\\Contoso.Notes_1.0.0.0_x64__abc",
            display_name="Contoso Notes",
            publisher="Contoso",
            display_version="1.0.0.0",
            install_date="",
            install_location="C:\\Program Files\\WindowsApps\\Contoso.Notes",
            uninstall_string="",
            quiet_uninstall_string="",
            estimated_size_bytes=4096,
            installer_type=JcAppInstallerType.APPX,
            hive=JcAppHive.APPX,
            is_windows_installer=False,
            has_quiet_uninstall=False,
            icon_source=str(png_path),
            package_full_name="Contoso.Notes_1.0.0.0_x64__abc",
            can_uninstall=True,
            is_store_app=True,
        )
        broken_app = JcInstalledApp(
            app_id="HKCU\\BrokenTool",
            display_name="Broken Tool",
            publisher="Legacy",
            display_version="0.5",
            install_date="",
            install_location="",
            uninstall_string="",
            quiet_uninstall_string="",
            estimated_size_bytes=1024,
            installer_type=JcAppInstallerType.WIN32,
            hive=JcAppHive.HKCU,
            is_windows_installer=False,
            has_quiet_uninstall=False,
            can_uninstall=False,
            is_store_app=False,
        )

        page._on_apps_loaded(MagicMock(apps=[store_app, broken_app]))
        page._stop_enrichment()

        assert str(png_path) in page._qicons_by_source
        assert not page.app_table.item(0, 0).icon().isNull()

        # Store app: both Uninstall and Force Remove enabled
        page.app_table.selectRow(0)
        assert page.uninstall_btn.isEnabled()
        assert page.force_remove_btn.isEnabled()

        # Broken app (missing UninstallString): Uninstall disabled, Force Remove enabled
        page.app_table.selectRow(1)
        assert not page.uninstall_btn.isEnabled()
        assert page.force_remove_btn.isEnabled()

        # Unified file + registry leftover preview table
        file_res = JcLeftoverScanResult(
            total_estimated_bytes=1024,
            was_cancelled=False,
            items=[
                JcLeftoverItem(
                    full_path="C:\\Temp\\BrokenTool\\data.bin",
                    approved_root="C:\\Temp\\BrokenTool",
                    size_bytes=1024,
                    category=JcLeftoverCategory.INSTALL_DIR,
                    is_locked=False,
                )
            ],
        )
        reg_res = JcRegistryScanResult(
            was_cancelled=False,
            items=[
                JcRegistryLeftoverItem(
                    hive=JcRegHive.HKCU_64,
                    is_value=False,
                    key_path="SOFTWARE\\BrokenTool",
                    value_name="",
                    reason="Application Registry Key",
                )
            ],
        )
        page._active_app = broken_app
        page._on_leftover_all_finished(file_res, reg_res)
        assert page.leftover_table.rowCount() == 2
        assert len(page._get_selected_leftovers()) == 1
        assert len(page._get_selected_registry_leftovers()) == 1
        assert "registry items selected" in page.lo_summary_label.text()
    finally:
        page.shutdown()


def test_uninstaller_service_synthesizes_quiet_msi_flags() -> None:
    """MSI uninstalls with prefer_quiet=True append /qn /norestart when missing."""
    mock_native = MagicMock()
    mock_native.run_app_uninstaller.return_value = MagicMock(
        exit_code=0,
        timed_out=False,
        was_cancelled=False,
        status=JcStatus.OK,
        message="Uninstaller completed.",
    )
    svc = UninstallerService(native_core=mock_native)

    msi_app = JcInstalledApp(
        app_id="msi_demo_1",
        display_name="MSI Demo",
        display_version="1.0",
        publisher="Acme",
        install_location=r"C:\Program Files\Acme\MSI Demo",
        uninstall_string="MsiExec.exe /I{00000000-0000-0000-0000-000000000001}",
        quiet_uninstall_string="",
        install_date="",
        estimated_size_bytes=0,
        installer_type=JcAppInstallerType.MSI,
        hive=JcAppHive.HKLM_64,
        is_windows_installer=True,
        has_quiet_uninstall=False,
        product_code="{00000000-0000-0000-0000-000000000001}",
    )

    svc.run_uninstaller(msi_app, prefer_quiet=True)
    assert mock_native.run_app_uninstaller.call_args.kwargs["uninstall_command"] == (
        "MsiExec.exe /I{00000000-0000-0000-0000-000000000001} /qn /norestart"
    )

    # Interactive mode preserves raw command without /qn
    svc.run_uninstaller(msi_app, prefer_quiet=False)
    assert mock_native.run_app_uninstaller.call_args.kwargs["uninstall_command"] == (
        "MsiExec.exe /I{00000000-0000-0000-0000-000000000001}"
    )

    # Already quiet command does not get duplicated
    already_quiet_msi = JcInstalledApp(
        app_id="msi_demo_2",
        display_name="MSI Quiet Demo",
        display_version="1.0",
        publisher="Acme",
        install_location="",
        uninstall_string="MsiExec.exe /X{00000000-0000-0000-0000-000000000002} /qb",
        quiet_uninstall_string="",
        install_date="",
        estimated_size_bytes=0,
        installer_type=JcAppInstallerType.MSI,
        hive=JcAppHive.HKLM_64,
        is_windows_installer=True,
        has_quiet_uninstall=False,
    )
    svc.run_uninstaller(already_quiet_msi, prefer_quiet=True)
    assert mock_native.run_app_uninstaller.call_args.kwargs["uninstall_command"] == (
        "MsiExec.exe /X{00000000-0000-0000-0000-000000000002} /qb"
    )

