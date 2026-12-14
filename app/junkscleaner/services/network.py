"""Network service: native diagnostics orchestration, HTTPS speed test, DNS benchmark,
and opt-in public IP/ISP inspection with cooperative cancellation.
"""

from __future__ import annotations

import ctypes
import http.client
import logging
import socket
import ssl
import struct
import threading
import time
import urllib.request
from collections.abc import Callable
from concurrent.futures import ThreadPoolExecutor
from dataclasses import dataclass
from urllib.parse import urlparse

from junkscleaner.native.ffi import JcNativeError, NativeCore, get_native_core
from junkscleaner.native.types import (
    JcLanScanResult,
    JcNetConnectionsResult,
    JcNetworkOverview,
    JcPingResult,
    JcPortProbeResult,
    JcTracerouteResult,
)

logger = logging.getLogger(__name__)


@dataclass(frozen=True)
class PublicIpInfo:
    """Opt-in external internet identity and routing metadata."""

    public_ip: str
    country_code: str
    colo: str
    tls_version: str
    http_version: str
    warp_status: str
    isp_org: str
    city: str
    error_message: str = ""


@dataclass(frozen=True)
class DnsBenchmarkEntry:
    """Measured DNS lookup latency for a resolver."""

    name: str
    server_ip: str
    avg_ms: float
    min_ms: float
    reachable: bool
    note: str = ""


@dataclass(frozen=True)
class NetworkSpeedTestResult:
    """Complete Download / Upload / Idle + Loaded Latency throughput test result."""

    download_mbps: float
    download_peak_mbps: float
    upload_mbps: float
    upload_peak_mbps: float
    idle_ping_ms: float
    idle_jitter_ms: float
    download_loaded_ping_ms: float
    upload_loaded_ping_ms: float
    packet_loss_percent: float
    bytes_downloaded: int
    bytes_uploaded: int
    duration_ms: int
    server_label: str
    was_cancelled: bool
    error_message: str = ""

    @property
    def bufferbloat_rating(self) -> str:
        """Classify loaded latency inflation during saturation."""
        loaded_max = max(self.download_loaded_ping_ms, self.upload_loaded_ping_ms)
        if self.idle_ping_ms <= 0 or loaded_max <= 0:
            return "Unknown"
        bloat = max(0.0, loaded_max - self.idle_ping_ms)
        if bloat < 15.0:
            return f"A+ Low Bloat (+{bloat:.0f} ms)"
        if bloat < 45.0:
            return f"B Moderate (+{bloat:.0f} ms)"
        if bloat < 100.0:
            return f"C High (+{bloat:.0f} ms)"
        return f"D Severe Bufferbloat (+{bloat:.0f} ms)"


def _build_dns_query_packet(domain: str, tx_id: int) -> bytes:
    """Build standard UDP DNS A-record query packet cleanly without external deps."""
    header = struct.pack("!HHHHHH", tx_id & 0xFFFF, 0x0100, 1, 0, 0, 0)
    labels = b"".join(
        bytes([len(part)]) + part.encode("ascii")
        for part in domain.strip(".").split(".")
        if part
    )
    question = labels + b"\x00" + struct.pack("!HH", 1, 1)  # QTYPE=A, QCLASS=IN
    return header + question


class NetworkService:
    """Thread-safe service coordinating native Rust network engines and Internet probes."""

    def __init__(self, native_core: NativeCore | None = None) -> None:
        self._native_core = native_core or get_native_core()
        self._cancel_token = ctypes.c_int32(0)
        self._cancel_event = threading.Event()
        self._lock = threading.Lock()

    def reset_cancel(self) -> None:
        self._cancel_token.value = 0
        self._cancel_event.clear()

    def cancel(self) -> None:
        self._cancel_token.value = 1
        self._cancel_event.set()

    def get_overview(self) -> JcNetworkOverview:
        return self._native_core.get_network_overview()

    def ping_host(self, host: str, count: int = 5, timeout_ms: int = 1500) -> JcPingResult:
        self.reset_cancel()
        return self._native_core.ping_host(
            host=host,
            count=count,
            timeout_ms=timeout_ms,
            cancel_token=self._cancel_token,
        )

    def trace_route(
        self,
        host: str,
        max_hops: int = 20,
        timeout_ms: int = 1200,
        progress_callback: Callable[[int, int, str], None] | None = None,
    ) -> JcTracerouteResult:
        self.reset_cancel()
        return self._native_core.trace_route(
            host=host,
            max_hops=max_hops,
            timeout_ms=timeout_ms,
            cancel_token=self._cancel_token,
            progress_callback=progress_callback,
        )

    def scan_lan_devices(
        self,
        subnet_cidr: str = "",
        timeout_ms: int = 250,
        include_ping_rtt: bool = True,
        progress_callback: Callable[[int, int, str], None] | None = None,
    ) -> JcLanScanResult:
        self.reset_cancel()
        return self._native_core.scan_lan_devices(
            subnet_cidr=subnet_cidr,
            timeout_ms=timeout_ms,
            include_ping_rtt=include_ping_rtt,
            cancel_token=self._cancel_token,
            progress_callback=progress_callback,
        )

    def probe_lan_ports(
        self,
        target_ip: str,
        custom_ports: list[int] | None = None,
        timeout_ms: int = 350,
    ) -> JcPortProbeResult:
        self.reset_cancel()
        return self._native_core.probe_lan_ports(
            target_ip=target_ip,
            custom_ports=custom_ports,
            timeout_ms=timeout_ms,
            cancel_token=self._cancel_token,
        )

    def list_connections(self) -> JcNetConnectionsResult:
        return self._native_core.list_network_connections()

    def fetch_public_ip_info(self, timeout_s: float = 4.5) -> PublicIpInfo:
        """Opt-in query returning Public IP, country, Cloudflare PoP, TLS, and optional ISP."""
        headers = {"User-Agent": "JunksCleaner-NetworkTest/1.0"}
        ctx = ssl.create_default_context()
        ip = ""
        country = ""
        colo = ""
        tls_v = ""
        http_v = ""
        warp = ""
        err_msg = ""

        try:
            req = urllib.request.Request(
                "https://speed.cloudflare.com/cdn-cgi/trace", headers=headers
            )
            with urllib.request.urlopen(req, timeout=timeout_s, context=ctx) as resp:
                body = resp.read(8192).decode("utf-8", errors="replace")
            kv: dict[str, str] = {}
            for line in body.splitlines():
                if "=" in line:
                    k, v = line.split("=", 1)
                    kv[k.strip()] = v.strip()
            ip = kv.get("ip", "")
            country = kv.get("loc", "")
            colo = kv.get("colo", "")
            tls_v = kv.get("tls", "")
            http_v = kv.get("http", "")
            warp = kv.get("warp", "")
        except Exception as exc:
            err_msg = str(exc)

        if not ip:
            try:
                req2 = urllib.request.Request("https://api.ipify.org", headers=headers)
                with urllib.request.urlopen(req2, timeout=timeout_s, context=ctx) as resp2:
                    ip = resp2.read(128).decode("utf-8", errors="replace").strip()
                    err_msg = ""
            except Exception as exc2:
                if not err_msg:
                    err_msg = str(exc2)

        isp_org = ""
        city = ""
        if ip:
            try:
                import json

                req3 = urllib.request.Request(
                    f"https://ipwho.is/{ip}?fields=connection,city,country_code",
                    headers=headers,
                )
                with urllib.request.urlopen(req3, timeout=3.0, context=ctx) as resp3:
                    data = json.loads(resp3.read(4096).decode("utf-8", errors="replace"))
                conn_info = data.get("connection") or {}
                isp_org = str(conn_info.get("isp") or conn_info.get("org") or "").strip()
                city = str(data.get("city") or "").strip()
                if not country:
                    country = str(data.get("country_code") or "").strip()
            except Exception:
                pass

        return PublicIpInfo(
            public_ip=ip or "Unavailable",
            country_code=country or "--",
            colo=colo or "--",
            tls_version=tls_v or "--",
            http_version=http_v or "--",
            warp_status=warp or "off",
            isp_org=isp_org or "--",
            city=city or "--",
            error_message=err_msg if not ip else "",
        )

    def benchmark_dns(
        self, domain: str = "cloudflare.com", samples: int = 3
    ) -> list[DnsBenchmarkEntry]:
        """Measure UDP DNS lookup latency across System and major public resolvers."""
        self.reset_cancel()
        resolvers: list[tuple[str, str, str]] = [
            ("Cloudflare", "1.1.1.1", "Privacy-focused edge"),
            ("Google DNS", "8.8.8.8", "Anycast global"),
            ("Quad9 Security", "9.9.9.9", "Malware blocking"),
            ("OpenDNS", "208.67.222.222", "Cisco Umbrella"),
        ]
        entries: list[DnsBenchmarkEntry] = []

        # 1. System OS resolver timing (`socket.getaddrinfo`)
        sys_rtts: list[float] = []
        for i in range(max(1, samples)):
            if self._cancel_event.is_set():
                break
            t0 = time.perf_counter()
            try:
                socket.getaddrinfo(f"r{i}.{domain}", 80, socket.AF_INET)
                sys_rtts.append((time.perf_counter() - t0) * 1000.0)
            except Exception:
                try:
                    t1 = time.perf_counter()
                    socket.getaddrinfo(domain, 80, socket.AF_INET)
                    sys_rtts.append((time.perf_counter() - t1) * 1000.0)
                except Exception:
                    pass
        entries.append(
            DnsBenchmarkEntry(
                name="System Default",
                server_ip="OS Resolver",
                avg_ms=(sum(sys_rtts) / len(sys_rtts)) if sys_rtts else 0.0,
                min_ms=min(sys_rtts) if sys_rtts else 0.0,
                reachable=bool(sys_rtts),
                note="Active adapter DNS",
            )
        )

        # 2. Direct UDP/53 queries to public resolvers
        for label, ip, note in resolvers:
            if self._cancel_event.is_set():
                break
            rtts: list[float] = []
            for idx in range(max(1, samples)):
                if self._cancel_event.is_set():
                    break
                pkt = _build_dns_query_packet(domain, 0x1000 + idx)
                sock = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
                sock.settimeout(1.2)
                try:
                    t0 = time.perf_counter()
                    sock.sendto(pkt, (ip, 53))
                    data, _ = sock.recvfrom(512)
                    if len(data) >= 12:
                        rtts.append((time.perf_counter() - t0) * 1000.0)
                except Exception:
                    pass
                finally:
                    sock.close()
            entries.append(
                DnsBenchmarkEntry(
                    name=label,
                    server_ip=ip,
                    avg_ms=(sum(rtts) / len(rtts)) if rtts else 0.0,
                    min_ms=min(rtts) if rtts else 0.0,
                    reachable=bool(rtts),
                    note=note,
                )
            )
        return entries

    def _run_download_phase(
        self,
        url: str,
        streams: int,
        duration_s: float,
        progress_cb: Callable[[str, int, float, str], None] | None,
    ) -> tuple[float, float, int, float, str | None]:
        parsed = urlparse(url)
        host = parsed.hostname or "speed.cloudflare.com"
        path = f"{parsed.path or '/'}?{parsed.query}" if parsed.query else (parsed.path or "/")
        ctx = ssl.create_default_context()

        total_bytes = 0
        byte_lock = threading.Lock()
        errors: list[str] = []
        stop_ev = threading.Event()

        def _worker() -> None:
            conn: http.client.HTTPSConnection | None = None
            try:
                conn = http.client.HTTPSConnection(host, timeout=5.0, context=ctx)
                while not stop_ev.is_set() and not self._cancel_event.is_set():
                    conn.request(
                        "GET",
                        path,
                        headers={"User-Agent": "JunksCleaner-SpeedTest/1.0"},
                    )
                    resp = conn.getresponse()
                    if resp.status >= 400:
                        errors.append(f"HTTP {resp.status}")
                        break
                    while not stop_ev.is_set() and not self._cancel_event.is_set():
                        chunk = resp.read(65536)
                        if not chunk:
                            break
                        with byte_lock:
                            nonlocal total_bytes
                            total_bytes += len(chunk)
            except Exception as exc:
                errors.append(str(exc))
            finally:
                if conn is not None:
                    try:
                        conn.close()
                    except Exception:
                        pass

        # Background loaded-latency probe during download saturation
        loaded_rtts: list[float] = []

        def _loaded_ping_probe() -> None:
            while not stop_ev.is_set() and not self._cancel_event.is_set():
                try:
                    p = self._native_core.ping_host("1.1.1.1", count=1, timeout_ms=1000)
                    if p.probes_received > 0:
                        loaded_rtts.append(p.avg_rtt_ms)
                except Exception:
                    pass
                time.sleep(0.5)

        t_start = time.perf_counter()
        last_t = t_start
        last_bytes = 0
        peak_mbps = 0.0
        server_hdr = None

        with ThreadPoolExecutor(max_workers=streams + 1) as pool:
            futs = [pool.submit(_worker) for _ in range(streams)]
            ping_fut = pool.submit(_loaded_ping_probe)

            while not self._cancel_event.is_set():
                elapsed = time.perf_counter() - t_start
                if elapsed >= duration_s or all(f.done() for f in futs):
                    break
                time.sleep(0.15)
                now = time.perf_counter()
                with byte_lock:
                    cur_bytes = total_bytes
                dt = max(0.05, now - last_t)
                inst_mbps = ((cur_bytes - last_bytes) * 8.0) / (dt * 1_000_000.0)
                if now - t_start >= 0.45:
                    peak_mbps = max(peak_mbps, inst_mbps)
                pct = min(49, 10 + int((elapsed / duration_s) * 40))
                if progress_cb is not None:
                    progress_cb("download", pct, inst_mbps, f"Downloading: {inst_mbps:.1f} Mbps")
                last_t = now
                last_bytes = cur_bytes

            stop_ev.set()
            for f in futs:
                f.result(timeout=2.0)
            try:
                ping_fut.result(timeout=1.5)
            except Exception:
                pass

        total_dt = max(0.1, time.perf_counter() - t_start)
        avg_mbps = (total_bytes * 8.0) / (total_dt * 1_000_000.0)
        peak_mbps = max(peak_mbps, avg_mbps)
        loaded_avg = sum(loaded_rtts) / len(loaded_rtts) if loaded_rtts else 0.0
        if total_bytes == 0 and errors:
            server_hdr = errors[0]
        return avg_mbps, peak_mbps, total_bytes, loaded_avg, server_hdr

    def _run_upload_phase(
        self,
        url: str,
        streams: int,
        duration_s: float,
        progress_cb: Callable[[str, int, float, str], None] | None,
    ) -> tuple[float, float, int, float, str | None]:
        parsed = urlparse(url)
        host = parsed.hostname or "speed.cloudflare.com"
        path = parsed.path or "/__up"
        ctx = ssl.create_default_context()
        payload_chunk = b"\x00" * 65536  # 64 KiB synthetic buffer (zero user data)
        chunks_per_post = 32  # 2 MiB per POST request

        total_bytes = 0
        byte_lock = threading.Lock()
        errors: list[str] = []
        stop_ev = threading.Event()

        def _worker() -> None:
            conn: http.client.HTTPSConnection | None = None
            try:
                conn = http.client.HTTPSConnection(host, timeout=5.0, context=ctx)
                while not stop_ev.is_set() and not self._cancel_event.is_set():
                    content_len = len(payload_chunk) * chunks_per_post
                    conn.putrequest("POST", path)
                    conn.putheader("User-Agent", "JunksCleaner-SpeedTest/1.0")
                    conn.putheader("Content-Type", "application/octet-stream")
                    conn.putheader("Content-Length", str(content_len))
                    conn.endheaders()
                    for _ in range(chunks_per_post):
                        if stop_ev.is_set() or self._cancel_event.is_set():
                            break
                        conn.send(payload_chunk)
                        with byte_lock:
                            nonlocal total_bytes
                            total_bytes += len(payload_chunk)
                    if not stop_ev.is_set() and not self._cancel_event.is_set():
                        resp = conn.getresponse()
                        resp.read(256)
            except Exception as exc:
                errors.append(str(exc))
            finally:
                if conn is not None:
                    try:
                        conn.close()
                    except Exception:
                        pass

        loaded_rtts: list[float] = []

        def _loaded_ping_probe() -> None:
            while not stop_ev.is_set() and not self._cancel_event.is_set():
                try:
                    p = self._native_core.ping_host("1.1.1.1", count=1, timeout_ms=1000)
                    if p.probes_received > 0:
                        loaded_rtts.append(p.avg_rtt_ms)
                except Exception:
                    pass
                time.sleep(0.5)

        t_start = time.perf_counter()
        last_t = t_start
        last_bytes = 0
        peak_mbps = 0.0

        with ThreadPoolExecutor(max_workers=streams + 1) as pool:
            futs = [pool.submit(_worker) for _ in range(streams)]
            ping_fut = pool.submit(_loaded_ping_probe)

            while not self._cancel_event.is_set():
                elapsed = time.perf_counter() - t_start
                if elapsed >= duration_s or all(f.done() for f in futs):
                    break
                time.sleep(0.15)
                now = time.perf_counter()
                with byte_lock:
                    cur_bytes = total_bytes
                dt = max(0.05, now - last_t)
                inst_mbps = ((cur_bytes - last_bytes) * 8.0) / (dt * 1_000_000.0)
                if now - t_start >= 0.45:
                    peak_mbps = max(peak_mbps, inst_mbps)
                pct = min(98, 52 + int((elapsed / duration_s) * 46))
                if progress_cb is not None:
                    progress_cb("upload", pct, inst_mbps, f"Uploading: {inst_mbps:.1f} Mbps")
                last_t = now
                last_bytes = cur_bytes

            stop_ev.set()
            for f in futs:
                try:
                    f.result(timeout=2.0)
                except Exception:
                    pass
            try:
                ping_fut.result(timeout=1.5)
            except Exception:
                pass

        total_dt = max(0.1, time.perf_counter() - t_start)
        avg_mbps = (total_bytes * 8.0) / (total_dt * 1_000_000.0)
        peak_mbps = max(peak_mbps, avg_mbps)
        loaded_avg = sum(loaded_rtts) / len(loaded_rtts) if loaded_rtts else 0.0
        err_out = errors[0] if (total_bytes == 0 and errors) else None
        return avg_mbps, peak_mbps, total_bytes, loaded_avg, err_out

    def run_speed_test(
        self,
        duration_per_phase_s: float = 6.0,
        streams: int = 4,
        progress_cb: Callable[[str, int, float, str], None] | None = None,
    ) -> NetworkSpeedTestResult:
        """Execute full Idle Ping + Multi-stream Download + Upload speed test."""
        self.reset_cancel()
        overall_start = time.perf_counter()
        server_label = "Cloudflare Edge (speed.cloudflare.com)"

        # 1. Idle Latency & Jitter
        if progress_cb is not None:
            progress_cb("ping", 3, 0.0, "Measuring idle ping & jitter (1.1.1.1)…")
        idle_ping = 0.0
        idle_jit = 0.0
        loss_pct = 0.0
        try:
            p = self._native_core.ping_host(
                "1.1.1.1", count=6, timeout_ms=1200, cancel_token=self._cancel_token
            )
            if p.probes_received == 0 and not self._cancel_event.is_set():
                p = self._native_core.ping_host(
                    "8.8.8.8", count=6, timeout_ms=1200, cancel_token=self._cancel_token
                )
            idle_ping = p.avg_rtt_ms
            idle_jit = p.jitter_ms
            loss_pct = p.packet_loss_percent
        except JcNativeError:
            pass

        if self._cancel_event.is_set():
            return NetworkSpeedTestResult(
                0.0,
                0.0,
                0.0,
                0.0,
                idle_ping,
                idle_jit,
                0.0,
                0.0,
                loss_pct,
                0,
                0,
                int((time.perf_counter() - overall_start) * 1000),
                server_label,
                True,
            )

        # 2. Multi-stream Download throughput
        dl_mbps, dl_peak, dl_bytes, dl_loaded, dl_err = self._run_download_phase(
            url="https://speed.cloudflare.com/__down?bytes=25000000",
            streams=max(1, min(8, streams)),
            duration_s=max(2.0, min(15.0, duration_per_phase_s)),
            progress_cb=progress_cb,
        )

        if self._cancel_event.is_set():
            return NetworkSpeedTestResult(
                dl_mbps,
                dl_peak,
                0.0,
                0.0,
                idle_ping,
                idle_jit,
                dl_loaded,
                0.0,
                loss_pct,
                dl_bytes,
                0,
                int((time.perf_counter() - overall_start) * 1000),
                server_label,
                True,
                dl_err or "",
            )

        # 3. Multi-stream Upload throughput
        ul_mbps, ul_peak, ul_bytes, ul_loaded, ul_err = self._run_upload_phase(
            url="https://speed.cloudflare.com/__up",
            streams=max(1, min(8, streams)),
            duration_s=max(2.0, min(15.0, duration_per_phase_s)),
            progress_cb=progress_cb,
        )

        if progress_cb is not None:
            progress_cb("done", 100, ul_mbps, "Speed test complete")

        err_msg = ""
        if dl_err and dl_bytes == 0:
            err_msg = f"Download error: {dl_err}"
        elif ul_err and ul_bytes == 0:
            err_msg = f"Upload warning: {ul_err}"

        return NetworkSpeedTestResult(
            download_mbps=dl_mbps,
            download_peak_mbps=dl_peak,
            upload_mbps=ul_mbps,
            upload_peak_mbps=ul_peak,
            idle_ping_ms=idle_ping,
            idle_jitter_ms=idle_jit,
            download_loaded_ping_ms=dl_loaded,
            upload_loaded_ping_ms=ul_loaded,
            packet_loss_percent=loss_pct,
            bytes_downloaded=dl_bytes,
            bytes_uploaded=ul_bytes,
            duration_ms=int((time.perf_counter() - overall_start) * 1000),
            server_label=server_label,
            was_cancelled=self._cancel_event.is_set(),
            error_message=err_msg,
        )
