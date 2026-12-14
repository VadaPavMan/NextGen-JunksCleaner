"""UI tests for NetworkPage tabs, themes, mock rendering, and table sorting."""

from __future__ import annotations

import os

from junkscleaner.native.ffi import NativeCore
from junkscleaner.native.types import (
    JcLanDevice,
    JcLanScanResult,
    JcNetAdapterKind,
    JcNetConnection,
    JcNetConnectionsResult,
    JcNetRiskLevel,
    JcNetworkAdapter,
    JcNetworkOverview,
    JcPingResult,
    JcPortProbeEntry,
    JcPortProbeResult,
    JcPortState,
    JcTracerouteHop,
    JcTracerouteResult,
)
from junkscleaner.services.network import (
    DnsBenchmarkEntry,
    NetworkService,
    NetworkSpeedTestResult,
)
from junkscleaner.views.network_page import NetworkPage
from PySide6.QtCore import Qt
from PySide6.QtWidgets import QApplication

os.environ["QT_QPA_PLATFORM"] = "offscreen"


def _sample_overview() -> JcNetworkOverview:
    wifi = JcNetworkAdapter(
        adapter_kind=JcNetAdapterKind.WIFI,
        is_up=True,
        is_default=True,
        has_wifi=True,
        dhcp_enabled=True,
        ipv4_prefix_len=24,
        mtu=1500,
        wifi_signal_percent=88,
        wifi_rssi_dbm=-54,
        wifi_channel=149,
        wifi_freq_mhz=5745,
        tx_link_mbps=866,
        rx_link_mbps=866,
        name="Wi-Fi",
        description="Intel(R) Wi-Fi 6E AX211 160MHz",
        mac_address="D8-BB-C1-10-20-30",
        mac_vendor="Intel Corporate",
        ipv4_address="192.168.1.45",
        subnet_mask="255.255.255.0",
        ipv6_address="fe80::1",
        gateway_ipv4="192.168.1.1",
        dhcp_server="192.168.1.1",
        dns_servers="1.1.1.1, 8.8.8.8",
        wifi_ssid="LabFiber-5G",
        wifi_bssid="B0:95:75:AA:BB:CC",
        wifi_phy_type="802.11ax (Wi-Fi 6)",
        wifi_band="5 GHz",
        wifi_auth="WPA3-Personal",
        wifi_cipher="GCMP-256",
        security_note="Strong encryption",
    )
    eth = JcNetworkAdapter(
        adapter_kind=JcNetAdapterKind.ETHERNET,
        is_up=False,
        is_default=False,
        has_wifi=False,
        dhcp_enabled=True,
        ipv4_prefix_len=0,
        mtu=1500,
        wifi_signal_percent=0,
        wifi_rssi_dbm=-100,
        wifi_channel=0,
        wifi_freq_mhz=0,
        tx_link_mbps=0,
        rx_link_mbps=0,
        name="Ethernet",
        description="Realtek PCIe GbE Family Controller",
        mac_address="00-11-22-33-44-55",
        mac_vendor="Unknown Vendor",
        ipv4_address="",
        subnet_mask="",
        ipv6_address="",
        gateway_ipv4="",
        dhcp_server="",
        dns_servers="",
        wifi_ssid="",
        wifi_bssid="",
        wifi_phy_type="",
        wifi_band="",
        wifi_auth="",
        wifi_cipher="",
        security_note="",
    )
    return JcNetworkOverview(
        has_default_route=True,
        primary_index=0,
        timestamp_ms=1700000000000,
        primary_gateway="192.168.1.1",
        primary_dns="1.1.1.1, 8.8.8.8",
        hostname="WORKSTATION-LAB",
        adapters=[wifi, eth],
    )


def test_network_page_tabs_and_themes(qapp: QApplication, native_core: NativeCore) -> None:
    """Verify NetworkPage renders all 4 sub-tabs cleanly across Light and Dark themes."""
    del qapp
    page = NetworkPage(service=NetworkService(native_core=native_core))
    try:
        assert page.sub_stack.count() == 4
        for idx, key in enumerate(NetworkPage.TAB_KEYS):
            page.switch_to_tab(key)
            assert page.sub_stack.currentIndex() == idx

        page.set_theme("light")
        assert page._theme_name == "light"
        # Verify active Light sub-tab icon is tinted crimson (#c0392b), never invisible white
        checked_btn = page._tab_buttons["lan"]
        assert checked_btn.isChecked() is True
        pm = checked_btn.icon().pixmap(15, 15).toImage()
        center_px = pm.pixelColor(7, 7)
        assert not (
            center_px.alpha() > 0
            and center_px.red() > 240
            and center_px.green() > 240
            and center_px.blue() > 240
        )
        assert "&&" in page._tab_buttons["overview"].text()
        page.set_theme("dark")
        assert page._theme_name == "dark"
    finally:
        page.shutdown()


def test_network_overview_and_speed_ui_population(
    qapp: QApplication, native_core: NativeCore
) -> None:
    """Verify mock overview, DNS benchmark, and Speed Test data populate cleanly."""
    del qapp
    page = NetworkPage(service=NetworkService(native_core=native_core))
    try:
        page.overview_tab._on_overview_loaded(_sample_overview())
        assert "LabFiber-5G" in page.overview_tab.lbl_conn_title.text()
        assert page.overview_tab.val_signal.text() == "88% (-54 dBm)"
        assert page.overview_tab.val_gateway.text() == "192.168.1.1"
        assert page.overview_tab.badge_security.text() == "WPA3-Personal / GCMP-256"

        # Switch adapter combo to Ethernet
        page.overview_tab.adapter_combo.setCurrentIndex(1)
        assert "Ethernet" in page.overview_tab.lbl_conn_title.text()

        # DNS benchmark table population & sorting
        dns_rows = [
            DnsBenchmarkEntry("Cloudflare", "1.1.1.1", 8.5, 6.2, True, "Privacy edge"),
            DnsBenchmarkEntry("Google DNS", "8.8.8.8", 14.2, 12.0, True, "Anycast"),
            DnsBenchmarkEntry("Quad9", "9.9.9.9", 0.0, 0.0, False, "Timed out"),
        ]
        page.overview_tab._on_dns_loaded(dns_rows)
        assert page.overview_tab.dns_table.rowCount() == 3
        for col in range(page.overview_tab.dns_table.columnCount()):
            page.overview_tab.dns_table.sortItems(col, Qt.AscendingOrder)
            page.overview_tab.dns_table.sortItems(col, Qt.DescendingOrder)

        # Speed test population
        st_res = NetworkSpeedTestResult(
            download_mbps=312.45,
            download_peak_mbps=360.0,
            upload_mbps=95.20,
            upload_peak_mbps=110.4,
            idle_ping_ms=11.4,
            idle_jitter_ms=1.8,
            download_loaded_ping_ms=19.0,
            upload_loaded_ping_ms=22.0,
            packet_loss_percent=0.0,
            bytes_downloaded=240_000_000,
            bytes_uploaded=70_000_000,
            duration_ms=12500,
            server_label="Cloudflare Edge",
            was_cancelled=False,
        )
        page.speed_tab._on_finished(st_res)
        assert "312.45 Mbps" in page.speed_tab.val_download.text()
        assert "95.20 Mbps" in page.speed_tab.val_upload.text()
        assert "Smooth" in page.speed_tab.badge_4k.text()
        assert "Great" in page.speed_tab.badge_gaming.text()
        assert "HD Ready" in page.speed_tab.badge_calls.text()
    finally:
        page.shutdown()


def test_network_diagnostics_and_lan_ui_sorting(
    qapp: QApplication, native_core: NativeCore
) -> None:
    """Verify Ping/Traceroute, LAN Scan, Port Probe, and Socket filtering + table sorting."""
    del qapp
    page = NetworkPage(service=NetworkService(native_core=native_core))
    try:
        ping_res = JcPingResult(
            host="1.1.1.1",
            resolved_ip="1.1.1.1",
            dns_resolve_ms=0.2,
            probes_sent=5,
            probes_received=5,
            packet_loss_percent=0.0,
            min_rtt_ms=7.5,
            avg_rtt_ms=9.2,
            max_rtt_ms=11.0,
            jitter_ms=1.1,
            last_ttl=58,
            was_cancelled=False,
            error_message="",
        )
        page.diagnostics_tab._on_ping_finished(ping_res)
        assert "9.2 / 7.5" in page.diagnostics_tab.val_avg.text()

        trace_res = JcTracerouteResult(
            resolved_ip="1.1.1.1",
            reached_target=True,
            was_cancelled=False,
            error_message="",
            hops=[
                JcTracerouteHop(1, False, 1.4, "192.168.1.1", "router.local"),
                JcTracerouteHop(2, True, 0.0, "*", "*"),
                JcTracerouteHop(3, False, 9.8, "1.1.1.1", "one.one.one.one"),
            ],
        )
        page.diagnostics_tab._on_trace_finished(trace_res)
        assert page.diagnostics_tab.hop_table.rowCount() == 3
        for col in range(page.diagnostics_tab.hop_table.columnCount()):
            page.diagnostics_tab.hop_table.sortItems(col, Qt.AscendingOrder)
            page.diagnostics_tab.hop_table.sortItems(col, Qt.DescendingOrder)

        lan_res = JcLanScanResult(
            subnet_cidr="192.168.1.0/24",
            gateway_ip="192.168.1.1",
            local_ip="192.168.1.45",
            hosts_probed=254,
            duration_ms=420,
            was_cancelled=False,
            devices=[
                JcLanDevice(
                    True,
                    False,
                    True,
                    1.2,
                    "192.168.1.1",
                    "B0:95:75:AA:BB:CC",
                    "TP-Link",
                    "gateway.lan",
                    "Gateway / Router",
                ),
                JcLanDevice(
                    False,
                    True,
                    True,
                    0.2,
                    "192.168.1.45",
                    "D8:BB:C1:10:20:30",
                    "Intel Corporate",
                    "this-pc.lan",
                    "This PC",
                ),
            ],
        )
        page.lan_tab._on_lan_progress(48, 254, "192.168.1.0/24")
        assert "48 / 254" in page.lan_tab.lbl_lan_status.text()
        page.lan_tab._on_lan_finished(lan_res)
        assert page.lan_tab.lan_table.rowCount() == 2
        for col in range(page.lan_tab.lan_table.columnCount()):
            page.lan_tab.lan_table.sortItems(col, Qt.AscendingOrder)
            page.lan_tab.lan_table.sortItems(col, Qt.DescendingOrder)

        port_res = JcPortProbeResult(
            target_ip="192.168.1.1",
            open_count=2,
            duration_ms=180,
            was_cancelled=False,
            entries=[
                JcPortProbeEntry(
                    53, JcPortState.OPEN, JcNetRiskLevel.INFO, "DNS", "", "Router resolver"
                ),
                JcPortProbeEntry(
                    23,
                    JcPortState.OPEN,
                    JcNetRiskLevel.HIGH,
                    "Telnet",
                    "BusyBox",
                    "Cleartext Telnet",
                ),
            ],
        )
        page.lan_tab._on_ports_finished(port_res)
        assert page.lan_tab.port_table.rowCount() == 2
        for col in range(page.lan_tab.port_table.columnCount()):
            page.lan_tab.port_table.sortItems(col, Qt.AscendingOrder)
            page.lan_tab.port_table.sortItems(col, Qt.DescendingOrder)

        conns_res = JcNetConnectionsResult(
            tcp_established_count=1,
            tcp_listening_count=1,
            udp_endpoint_count=1,
            connections=[
                JcNetConnection(
                    1234,
                    51420,
                    443,
                    False,
                    "TCP",
                    "192.168.1.45",
                    "1.1.1.1",
                    "ESTABLISHED",
                    "chrome.exe",
                ),
                JcNetConnection(
                    4, 445, 0, True, "TCP", "0.0.0.0", "0.0.0.0", "LISTENING", "System"
                ),
                JcNetConnection(
                    555, 5353, 0, True, "UDP", "0.0.0.0", "*", "BOUND", "svchost.exe"
                ),
            ],
        )
        page.lan_tab._on_connections_loaded(conns_res)
        assert page.lan_tab.conn_table.rowCount() == 3

        idx_est = page.lan_tab.conn_filter_combo.findData("established")
        page.lan_tab.conn_filter_combo.setCurrentIndex(idx_est)
        assert page.lan_tab.conn_table.rowCount() == 1

        idx_all = page.lan_tab.conn_filter_combo.findData("all")
        page.lan_tab.conn_filter_combo.setCurrentIndex(idx_all)
        assert page.lan_tab.conn_table.rowCount() == 3
        for col in range(page.lan_tab.conn_table.columnCount()):
            page.lan_tab.conn_table.sortItems(col, Qt.AscendingOrder)
            page.lan_tab.conn_table.sortItems(col, Qt.DescendingOrder)
    finally:
        page.shutdown()
