#!/usr/bin/env python3
"""A local stand-in for hostd and the bridge, for testing the shell without a Sunshine host.

Serves the built web app (web/dist) with a mocked /api, and a WebTransport endpoint that loops the
60 recorded H.264 frames in fixtures/tap at 60 fps. Needs aioquic:
  nix-shell -p 'python3.withPackages (p: [ p.aioquic ])' --run 'desktop/test/server.py'
Ports (loopback only): 18480 app, 18481 a second origin, 18482 https with an untrusted
certificate, 18483/udp WebTransport.
"""
import asyncio
import datetime
import hashlib
import ipaddress
import json
import ssl
import struct
import tempfile
import threading
import time
from functools import partial
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

from aioquic.asyncio import QuicConnectionProtocol, serve
from aioquic.h3.connection import H3_ALPN, H3Connection
from aioquic.h3.events import HeadersReceived
from aioquic.quic.configuration import QuicConfiguration
from aioquic.quic.events import ConnectionTerminated, ProtocolNegotiated
from cryptography import x509
from cryptography.hazmat.primitives import hashes, serialization
from cryptography.hazmat.primitives.asymmetric import ec
from cryptography.x509.oid import NameOID

ROOT = Path(__file__).resolve().parents[2]
APP, OTHER, BADTLS, WT = 18480, 18481, 18482, 18483
TAP_HEADER = 44
# A DS game, so the Stream page offers its pop-out window.
DS = {"id": "emu:melonds:test", "appid": 7, "name": "Test DS", "emulator": "melonds", "system": "nds", "source": "emu", "installed": True}
FRAMES = [p.read_bytes()[TAP_HEADER:] for p in sorted((ROOT / "fixtures/tap").glob("*.bin"))]


def certificate(directory):
    """ECDSA P-256 for 10 days, which serverCertificateHashes accepts."""
    key = ec.generate_private_key(ec.SECP256R1())
    name = x509.Name([x509.NameAttribute(NameOID.COMMON_NAME, "localhost")])
    now = datetime.datetime.now(datetime.timezone.utc)
    cert = (
        x509.CertificateBuilder()
        .subject_name(name)
        .issuer_name(name)
        .public_key(key.public_key())
        .serial_number(x509.random_serial_number())
        .not_valid_before(now - datetime.timedelta(minutes=5))
        .not_valid_after(now + datetime.timedelta(days=10))
        .add_extension(x509.SubjectAlternativeName([x509.IPAddress(ipaddress.ip_address("127.0.0.1"))]), False)
        .sign(key, hashes.SHA256())
    )
    pem, keyfile = Path(directory, "cert.pem"), Path(directory, "key.pem")
    pem.write_bytes(cert.public_bytes(serialization.Encoding.PEM))
    keyfile.write_bytes(
        key.private_bytes(serialization.Encoding.PEM, serialization.PrivateFormat.PKCS8, serialization.NoEncryption())
    )
    return pem, keyfile, hashlib.sha256(cert.public_bytes(serialization.Encoding.DER)).hexdigest()


class Api(SimpleHTTPRequestHandler):
    def __init__(self, *args, cert_hash="", **kwargs):
        self.cert_hash = cert_hash
        super().__init__(*args, directory=str(ROOT / "web/dist"), **kwargs)

    def log_message(self, *args):
        pass

    def do_GET(self):
        path = self.path.split("?")[0]
        if not path.startswith("/api/"):
            return super().do_GET()
        live = {
            "state": "live",
            "preset": "balanced",
            "codec": "h264",
            "appid": DS["appid"],
            "gameId": DS["id"],
            "wt": f"https://127.0.0.1:{WT}/",
            "hash": self.cert_hash,
            "width": 1920,
            "height": 1080,
            "fps": 60,
            "bitrateKbps": 20000,
        }
        body = {
            "/api/stream": live,
            "/api/host": {"name": "test", "sunshine": "ready", "uptimeS": 1, "path": "direct", "relay": None},
            "/api/games": {"games": [DS], "ownedAvailable": False},
            "/api/prefs": {"prefs": {}},
        }.get(path)
        data = json.dumps(body or {}).encode()
        self.send_response(200 if body else 404)
        self.send_header("content-type", "application/json")
        self.send_header("content-length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)


class Bridge(QuicConnectionProtocol):
    def __init__(self, *args, **kwargs):
        super().__init__(*args, **kwargs)
        self.h3 = None
        self.task = None

    def quic_event_received(self, event):
        if isinstance(event, ProtocolNegotiated):
            self.h3 = H3Connection(self._quic, enable_webtransport=True)
        elif isinstance(event, ConnectionTerminated) and self.task:
            self.task.cancel()
        if self.h3 is None:
            return
        for e in self.h3.handle_event(event):
            if isinstance(e, HeadersReceived) and dict(e.headers).get(b":method") == b"CONNECT":
                self.h3.send_headers(e.stream_id, [(b":status", b"200"), (b"sec-webtransport-http3-draft", b"draft02")])
                self.transmit()
                print("webtransport session opened", flush=True)
                self.task = asyncio.ensure_future(self.stream(e.stream_id))

    async def stream(self, session):
        index = 0
        due = time.monotonic()
        while True:
            now = time.monotonic_ns()
            n = index % len(FRAMES)
            header = struct.pack("<IBQQ", index + 1, 1 if n == 0 else 0, now - 3_000_000, now)
            stream_id = self.h3.create_webtransport_stream(session, is_unidirectional=True)
            self._quic.send_stream_data(stream_id, header + FRAMES[n], end_stream=True)
            self.transmit()
            index += 1
            due += 1 / 60
            await asyncio.sleep(max(0, due - time.monotonic()))


async def main():
    with tempfile.TemporaryDirectory() as tmp:
        cert, key, cert_hash = certificate(tmp)
        for port in (APP, OTHER, BADTLS):
            server = ThreadingHTTPServer(("127.0.0.1", port), partial(Api, cert_hash=cert_hash))
            if port == BADTLS:
                ctx = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
                ctx.load_cert_chain(cert, key)
                server.socket = ctx.wrap_socket(server.socket, server_side=True)
                server.handle_error = lambda *a: None
            threading.Thread(target=server.serve_forever, daemon=True).start()
        config = QuicConfiguration(alpn_protocols=H3_ALPN, is_client=False, max_datagram_frame_size=65536)
        config.load_cert_chain(cert, key)
        await serve("127.0.0.1", WT, configuration=config, create_protocol=Bridge)
        print(f"ready: http://127.0.0.1:{APP}/  ({len(FRAMES)} frames)", flush=True)
        await asyncio.Event().wait()


asyncio.run(main())
