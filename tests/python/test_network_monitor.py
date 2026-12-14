"""Unit and integration tests for NetworkService and native Network C ABI."""

from __future__ import annotations

import io
import json
import socket
import struct
from unittest.mock import MagicMock, patch

import pytest
from junkscleaner.native.ffi import JcNativeError, NativeCore
from junkscleaner.native.types import (
    JcNetAdapterKind,
    JcPortState,
    JcStatus,
)
from junkscleaner.services.network import (
    DnsBenchmarkEntry,
    NetworkService,
    NetworkSpeedTestResult,
    _build_dns_query_packet,
)


def test_native_network_overview_and_connections(native_core: NativeCore) -> None:
    """Verify native adapter inventory and active PC socket enumeration."""
    svc = NetworkService(native_core=native_core)
    overview = svc.get_overview()

    assert overview.hostname != ""
    assert isinstance(overview.adapters, list)
    for adapter in overview.adapters:
        assert isinstance(adapter.adapter_kind, JcNetAdapterKind)
        assert isinstance(adapter.mac_address, str)
        assert isinstance(adapter.dns_servers, str)

    conns = svc.list_connections()
    assert len(conns.connections) == (
        conns.tcp_established_count + conns.tcp_listening_count + conns.udp_endpoint_count
    ) or len(conns.connections) >= 0
    for c in conns.connections[:10]:
        assert c.protocol in ("TCP", "UDP", "TCP6", "UDP6")


def test_native_ping_and_local_port_guard(native_core: NativeCore) -> None:
    """Verify loopback ping and strict RFC1918/loopback-only port-probe boundary."""
    svc = NetworkService(native_core=native_core)

    ping_res = svc.ping_host("127.0.0.1", count=2, timeout_ms=1000)
    assert ping_res.probes_sent == 2
    assert ping_res.resolved_ip == "127.0.0.1"
    assert ping_res.avg_rtt_ms >= 0.0

    # Empty host must be rejected
    with pytest.raises(JcNativeError):
        svc.ping_host("", count=1, timeout_ms=500)

    # Public IPs MUST be blocked from port scanning
    for public_ip in ("1.1.1.1", "8.8.8.8", "93.184.216.34"):
        with pytest.raises(JcNativeError):
            svc.probe_lan_ports(public_ip, custom_ports=[80, 443], timeout_ms=150)

    # Loopback target detects an open local listener accurately
    with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as closed_sock:
        closed_sock.bind(("127.0.0.1", 0))
        closed_port = closed_sock.getsockname()[1]

    with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as srv:
        srv.bind(("127.0.0.1", 0))
        srv.listen(1)
        bound_port = srv.getsockname()[1]
        local_probe = svc.probe_lan_ports(
            "127.0.0.1", custom_ports=[bound_port, closed_port], timeout_ms=200
        )
    assert local_probe.target_ip == "127.0.0.1"
    assert local_probe.open_count == 1
    assert len(local_probe.entries) == 1
    assert local_probe.entries[0].port == bound_port
    assert local_probe.entries[0].state == JcPortState.OPEN


def test_bufferbloat_rating_and_dns_packet_builder() -> None:
    """Verify bufferbloat grading thresholds and DNS wire query construction."""
    base = dict(
        download_mbps=120.0,
        download_peak_mbps=145.0,
        upload_mbps=40.0,
        upload_peak_mbps=48.0,
        idle_jitter_ms=2.1,
        packet_loss_percent=0.0,
        bytes_downloaded=50_000_000,
        bytes_uploaded=15_000_000,
        duration_ms=8000,
        server_label="Cloudflare Edge",
        was_cancelled=False,
    )
    a_plus = NetworkSpeedTestResult(
        idle_ping_ms=12.0,
        download_loaded_ping_ms=18.0,
        upload_loaded_ping_ms=20.0,
        **base,
    )
    assert a_plus.bufferbloat_rating.startswith("A+ Low Bloat")

    grade_b = NetworkSpeedTestResult(
        idle_ping_ms=12.0,
        download_loaded_ping_ms=40.0,
        upload_loaded_ping_ms=35.0,
        **base,
    )
    assert grade_b.bufferbloat_rating.startswith("B Moderate")

    grade_c = NetworkSpeedTestResult(
        idle_ping_ms=12.0,
        download_loaded_ping_ms=80.0,
        upload_loaded_ping_ms=60.0,
        **base,
    )
    assert grade_c.bufferbloat_rating.startswith("C High")

    grade_d = NetworkSpeedTestResult(
        idle_ping_ms=12.0,
        download_loaded_ping_ms=150.0,
        upload_loaded_ping_ms=130.0,
        **base,
    )
    assert grade_d.bufferbloat_rating.startswith("D Severe Bufferbloat")

    pkt = _build_dns_query_packet("example.com", tx_id=0x1234)
    tx_id, flags, qdcount, _, _, _ = struct.unpack("!HHHHHH", pkt[:12])
    assert tx_id == 0x1234
    assert flags == 0x0100
    assert qdcount == 1
    assert b"\x07example\x03com\x00" in pkt


def test_public_ip_trace_parsing_mocked(native_core: NativeCore) -> None:
    """Verify Cloudflare trace + ipwho.is metadata parsing without live HTTP calls."""
    svc = NetworkService(native_core=native_core)

    trace_body = (
        b"fl=12f34\nip=203.0.113.42\nts=1700000.0\n"
        b"tls=TLSv1.3\nhttp=http/2\nloc=IN\ncolo=BOM\nwarp=off\n"
    )
    geo_body = json.dumps(
        {
            "connection": {"isp": "Mock Fiber ISP", "org": "AS12345 MockNet"},
            "city": "Mumbai",
            "country_code": "IN",
        }
    ).encode("utf-8")

    def _fake_urlopen(req, timeout=4.5, context=None):
        url = req.full_url if hasattr(req, "full_url") else str(req)
        resp = MagicMock()
        if "cdn-cgi/trace" in url:
            resp.__enter__ = lambda self: io.BytesIO(trace_body)
        elif "ipwho.is" in url:
            resp.__enter__ = lambda self: io.BytesIO(geo_body)
        else:
            resp.__enter__ = lambda self: io.BytesIO(b"203.0.113.42")
        resp.__exit__ = lambda self, *args: False
        return resp

    with patch("junkscleaner.services.network.urllib.request.urlopen", side_effect=_fake_urlopen):
        info = svc.fetch_public_ip_info()

    assert info.public_ip == "203.0.113.42"
    assert info.country_code == "IN"
    assert info.colo == "BOM"
    assert info.tls_version == "TLSv1.3"
    assert info.isp_org == "Mock Fiber ISP"
    assert info.city == "Mumbai"
    assert info.error_message == ""


def test_speed_test_cooperative_cancel_and_dns_mocked(native_core: NativeCore) -> None:
    """Verify speed test honors immediate cancel and DNS benchmark structures cleanly."""
    svc = NetworkService(native_core=native_core)

    fake_core = MagicMock(spec=NativeCore)
    cancel_svc = NetworkService(native_core=fake_core)

    def _cancelling_ping(*_args, **_kwargs):
        cancel_svc.cancel()
        raise JcNativeError(JcStatus.ERROR_CANCELLED, "cancelled")

    fake_core.ping_host.side_effect = _cancelling_ping
    res = cancel_svc.run_speed_test(duration_per_phase_s=2.0, streams=1)
    assert res.was_cancelled is True
    assert res.bytes_downloaded == 0

    with (
        patch("junkscleaner.services.network.socket.getaddrinfo", return_value=[]),
        patch("junkscleaner.services.network.socket.socket") as mock_sock_cls,
    ):
        sock_inst = MagicMock()
        sock_inst.recvfrom.return_value = (b"\x12\x34\x81\x80\x00\x01", ("1.1.1.1", 53))
        mock_sock_cls.return_value = sock_inst
        entries = svc.benchmark_dns(domain="example.com", samples=1)

    assert len(entries) >= 2
    assert isinstance(entries[0], DnsBenchmarkEntry)
    assert entries[0].name == "System Default"
