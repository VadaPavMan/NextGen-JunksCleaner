"""Background QThread workers for non-blocking Network Test operations."""

from __future__ import annotations

from PySide6.QtCore import QThread, Signal

from junkscleaner.native.types import (
    JcLanScanResult,
    JcNetConnectionsResult,
    JcNetworkOverview,
    JcPingResult,
    JcPortProbeResult,
    JcTracerouteResult,
)
from junkscleaner.services.network import (
    DnsBenchmarkEntry,
    NetworkService,
    NetworkSpeedTestResult,
    PublicIpInfo,
)


class _BaseNetworkWorker(QThread):
    """Shared worker base supporting cooperative cancellation."""

    failed = Signal(str)

    def __init__(self, service: NetworkService, parent=None) -> None:
        super().__init__(parent)
        self.service = service

    def cancel(self) -> None:
        self.service.cancel()


class NetworkOverviewWorker(_BaseNetworkWorker):
    finished_overview = Signal(object)  # JcNetworkOverview

    def run(self) -> None:
        try:
            res: JcNetworkOverview = self.service.get_overview()
            self.finished_overview.emit(res)
        except Exception as exc:
            self.failed.emit(str(exc))


class PublicIpWorker(_BaseNetworkWorker):
    finished_public_ip = Signal(object)  # PublicIpInfo

    def run(self) -> None:
        try:
            info: PublicIpInfo = self.service.fetch_public_ip_info()
            self.finished_public_ip.emit(info)
        except Exception as exc:
            self.failed.emit(str(exc))


class DnsBenchmarkWorker(_BaseNetworkWorker):
    finished_dns = Signal(object)  # list[DnsBenchmarkEntry]

    def __init__(
        self, service: NetworkService, domain: str = "cloudflare.com", parent=None
    ) -> None:
        super().__init__(service, parent)
        self.domain = domain

    def run(self) -> None:
        try:
            rows: list[DnsBenchmarkEntry] = self.service.benchmark_dns(domain=self.domain)
            self.finished_dns.emit(rows)
        except Exception as exc:
            self.failed.emit(str(exc))


class SpeedTestWorker(_BaseNetworkWorker):
    progress = Signal(str, int, float, str)  # stage, percent, mbps, message
    finished_speed = Signal(object)  # NetworkSpeedTestResult

    def __init__(
        self,
        service: NetworkService,
        duration_per_phase_s: float = 6.0,
        streams: int = 4,
        parent=None,
    ) -> None:
        super().__init__(service, parent)
        self.duration_per_phase_s = duration_per_phase_s
        self.streams = streams

    def _on_progress(self, stage: str, percent: int, mbps: float, msg: str) -> None:
        self.progress.emit(stage, percent, mbps, msg)

    def run(self) -> None:
        try:
            res: NetworkSpeedTestResult = self.service.run_speed_test(
                duration_per_phase_s=self.duration_per_phase_s,
                streams=self.streams,
                progress_cb=self._on_progress,
            )
            self.finished_speed.emit(res)
        except Exception as exc:
            self.failed.emit(str(exc))


class PingWorker(_BaseNetworkWorker):
    finished_ping = Signal(object)  # JcPingResult

    def __init__(
        self,
        service: NetworkService,
        host: str,
        count: int = 6,
        timeout_ms: int = 1500,
        parent=None,
    ) -> None:
        super().__init__(service, parent)
        self.host = host
        self.count = count
        self.timeout_ms = timeout_ms

    def run(self) -> None:
        try:
            res: JcPingResult = self.service.ping_host(
                host=self.host, count=self.count, timeout_ms=self.timeout_ms
            )
            self.finished_ping.emit(res)
        except Exception as exc:
            self.failed.emit(str(exc))


class TracerouteWorker(_BaseNetworkWorker):
    progress = Signal(object, object, str)  # hop, rtt_ms, ip
    finished_trace = Signal(object)  # JcTracerouteResult

    def __init__(
        self,
        service: NetworkService,
        host: str,
        max_hops: int = 20,
        timeout_ms: int = 1200,
        parent=None,
    ) -> None:
        super().__init__(service, parent)
        self.host = host
        self.max_hops = max_hops
        self.timeout_ms = timeout_ms

    def _emit_hop(self, hop: int, rtt: int, ip: str) -> None:
        self.progress.emit(hop, rtt, ip)

    def run(self) -> None:
        try:
            res: JcTracerouteResult = self.service.trace_route(
                host=self.host,
                max_hops=self.max_hops,
                timeout_ms=self.timeout_ms,
                progress_callback=self._emit_hop,
            )
            self.finished_trace.emit(res)
        except Exception as exc:
            self.failed.emit(str(exc))


class LanScanWorker(_BaseNetworkWorker):
    progress = Signal(object, object, str)  # probed, total, cidr
    finished_lan = Signal(object)  # JcLanScanResult

    def __init__(
        self,
        service: NetworkService,
        subnet_cidr: str = "",
        timeout_ms: int = 250,
        include_ping_rtt: bool = True,
        parent=None,
    ) -> None:
        super().__init__(service, parent)
        self.subnet_cidr = subnet_cidr
        self.timeout_ms = timeout_ms
        self.include_ping_rtt = include_ping_rtt

    def _emit_prog(self, probed: int, total: int, cidr: str) -> None:
        self.progress.emit(probed, total, cidr)

    def run(self) -> None:
        try:
            res: JcLanScanResult = self.service.scan_lan_devices(
                subnet_cidr=self.subnet_cidr,
                timeout_ms=self.timeout_ms,
                include_ping_rtt=self.include_ping_rtt,
                progress_callback=self._emit_prog,
            )
            self.finished_lan.emit(res)
        except Exception as exc:
            self.failed.emit(str(exc))


class PortProbeWorker(_BaseNetworkWorker):
    finished_ports = Signal(object)  # JcPortProbeResult

    def __init__(
        self,
        service: NetworkService,
        target_ip: str,
        custom_ports: list[int] | None = None,
        timeout_ms: int = 350,
        parent=None,
    ) -> None:
        super().__init__(service, parent)
        self.target_ip = target_ip
        self.custom_ports = custom_ports
        self.timeout_ms = timeout_ms

    def run(self) -> None:
        try:
            res: JcPortProbeResult = self.service.probe_lan_ports(
                target_ip=self.target_ip,
                custom_ports=self.custom_ports,
                timeout_ms=self.timeout_ms,
            )
            self.finished_ports.emit(res)
        except Exception as exc:
            self.failed.emit(str(exc))


class ConnectionsWorker(_BaseNetworkWorker):
    finished_connections = Signal(object)  # JcNetConnectionsResult

    def run(self) -> None:
        try:
            res: JcNetConnectionsResult = self.service.list_connections()
            self.finished_connections.emit(res)
        except Exception as exc:
            self.failed.emit(str(exc))
