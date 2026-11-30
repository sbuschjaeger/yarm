"""Run a compiled interoperability probe in a disposable loopback Synapse."""
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from threading import Thread
from urllib.parse import parse_qs, urlsplit
import json
import os
from pathlib import Path
import secrets
import socket
import subprocess
import sys
import tempfile
import time
from urllib.request import Request, urlopen

import yaml


def api(base, path, data, token=None, method="POST"):
    headers = {"Content-Type": "application/json"}
    if token:
        headers["Authorization"] = f"Bearer {token}"
    request = Request(base + "/v3/" + path, json.dumps(data).encode(), headers, method=method)
    with urlopen(request, timeout=15) as response:
        return json.load(response)


def run(executable, args):
    with tempfile.TemporaryDirectory() as directory:
        config_path = Path(directory, "homeserver.yaml")
        subprocess.run(["synapse_homeserver", "--server-name", "localhost", "--config-path",
                        str(config_path), "--generate-config", "--report-stats=no"],
                       cwd=directory, check=True)
        config = yaml.safe_load(config_path.read_text())
        with socket.socket() as sock:
            sock.bind(("127.0.0.1", 0))
            port = sock.getsockname()[1]
        ticket = secrets.token_urlsafe()
        class Cas(BaseHTTPRequestHandler):
            def log_message(self, *args):
                pass

            def do_GET(self):
                uri = urlsplit(self.path)
                args = parse_qs(uri.query)
                service = args.get("service", [""])[0]
                if not service.startswith(f"http://127.0.0.1:{port}/_matrix/"):
                    self.send_error(400)
                elif uri.path == "/login":
                    self.send_response(302)
                    self.send_header("Location", service + "&ticket=" + ticket)
                    self.end_headers()
                elif uri.path.endswith("/proxyValidate") and args.get("ticket") == [ticket]:
                    self.send_response(200)
                    self.end_headers()
                    self.wfile.write(b'<cas:serviceResponse xmlns:cas="http://www.yale.edu/tp/cas"><cas:authenticationSuccess><cas:user>ssofixture</cas:user></cas:authenticationSuccess></cas:serviceResponse>')
                else:
                    self.send_error(404)

        cas = ThreadingHTTPServer(("127.0.0.1", 0), Cas)
        Thread(target=cas.serve_forever, daemon=True).start()
        browser = Path(directory, "xdg-open")
        browser.write_text('#!/bin/sh\nexec curl -fsSL --max-time 20 --noproxy "*" "$1" -o /dev/null\n')
        browser.chmod(0o700)
        config.update(public_baseurl=f"http://127.0.0.1:{port}/",
                      cas_config=dict(server_url=f"http://127.0.0.1:{cas.server_port}"),
                      sso=dict(client_whitelist=["http://127.0.0.1:", "http://localhost:"]),
                      listeners=[dict(port=port, type="http", bind_addresses=["127.0.0.1"],
                                      resources=[dict(names=["client"])])],
                      enable_registration=True, enable_registration_without_verification=True,
                      trusted_key_servers=[], federation_domain_whitelist=[], report_stats=False,
                      rc_login={key: dict(per_second=50, burst_count=100)
                                for key in ("address", "account", "failed_attempts")},
                      rc_room_creation=dict(per_second=1000, burst_count=2000),
                      rc_message=dict(per_second=1000, burst_count=2000),
                      rc_joins=dict(local=dict(per_second=1000, burst_count=2000)))
        config_path.write_text(yaml.safe_dump(config))
        proc = subprocess.Popen(["synapse_homeserver", "-c", str(config_path)], cwd=directory)
        try:
            base = f"http://127.0.0.1:{port}/_matrix/client"
            for _ in range(200):
                try:
                    with urlopen(base + "/versions", timeout=1):
                        break
                except OSError:
                    if proc.poll() is not None:
                        raise RuntimeError("Synapse exited during startup")
                    time.sleep(0.1)
            password = secrets.token_urlsafe()
            token = api(base, "register", dict(username="probe", password=password,
                                               auth={"type": "m.login.dummy"}))["access_token"]
            room = api(base, "createRoom", {"name": "Fixture room"}, token)["room_id"]
            event = api(base, f"rooms/{room}/send/m.room.message/one",
                        dict(msgtype="m.text", body="feasibility"), token, "PUT")["event_id"]
            peer_password = secrets.token_urlsafe()
            peer = api(base, "register", dict(username="peer", password=peer_password,
                                               auth={"type": "m.login.dummy"}))["access_token"]
            api(base, f"rooms/{room}/invite", {"user_id": "@peer:localhost"}, token)
            api(base, f"rooms/{room}/join", {}, peer)
            total = int(os.environ.get("MATRIX_TEST_SCALE", "1"))
            if total > 1:
                from concurrent.futures import ThreadPoolExecutor
                def seed(index):
                    account = token if index % 2 else peer
                    rid = api(base, "createRoom", {"name": f"Scale room {index:04}"}, account)["room_id"]
                    for seq in range(10):
                        api(base, f"rooms/{rid}/send/m.room.message/{seq}",
                            dict(msgtype="m.text", body=f"scale fixture message {seq}"), account, "PUT")
                with ThreadPoolExecutor(max_workers=4) as workers:
                    list(workers.map(seed, range(1, total)))
            env = dict(os.environ, PATH=directory + os.pathsep + os.environ["PATH"], MATRIX_TEST_USER="probe", MATRIX_TEST_PASSWORD=password,
                       MATRIX_TEST_PORT=str(port), MATRIX_TEST_ROOM=room, MATRIX_TEST_EVENT=event,
                       MATRIX_TEST_QUERY="feasibility", MATRIX_TEST_SECOND_PASSWORD=peer_password,
                       XDG_DATA_HOME=str(Path(directory, "app-data")),
                       XDG_CONFIG_HOME=directory, XDG_CACHE_HOME=directory)
            subprocess.run([executable, *args], env=env, check=True, timeout=240)
        finally:
            cas.shutdown()
            cas.server_close()
            proc.terminate()
            proc.wait(timeout=20)


if __name__ == "__main__":
    run(str(Path(sys.argv[1]).resolve()), sys.argv[2:])
