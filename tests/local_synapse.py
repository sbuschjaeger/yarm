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


def run(executable, args, demo=False):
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
                      max_upload_size="40M", enable_registration=True, enable_registration_without_verification=True,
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
            preview = demo or bool(os.environ.get("MATRIX_TEST_SCREENSHOT"))
            title = "Design room" if preview else "Fixture room"
            room = api(base, "createRoom", {"name": title, "room_alias_name": "fixture"}, token)["room_id"]
            event = api(base, f"rooms/{room}/send/m.room.message/one",
                        dict(msgtype="m.text", body="feasibility"), token, "PUT")["event_id"]
            peer_password = secrets.token_urlsafe()
            peer = api(base, "register", dict(username="peer", password=peer_password,
                                               auth={"type": "m.login.dummy"}))["access_token"]
            api(base, f"rooms/{room}/invite", {"user_id": "@peer:localhost"}, token)
            api(base, f"rooms/{room}/join", {}, peer)
            if os.environ.get("MATRIX_TEST_DRAG_COPY"):
                api(base, f"user/@probe:localhost/rooms/{room}/tags/u.Research",
                    {"order": 0.25}, token, "PUT")
                for seq in range(5):
                    api(base, f"rooms/{room}/send/m.room.message/drag-{seq}",
                        dict(msgtype="m.text", body=f"Selectable café message {seq}"), peer, "PUT")
            if os.environ.get("MATRIX_TEST_HISTORY"):
                second_room = api(base, "createRoom", {"name": "Activity ordering"}, token)["room_id"]
                api(base, f"rooms/{second_room}/invite", {"user_id": "@peer:localhost"}, token)
                api(base, f"rooms/{second_room}/join", {}, peer)
                for seq in range(32):
                    api(base, f"rooms/{room}/send/m.room.message/history-{seq}",
                        dict(msgtype="m.text", body="feasibility review" if seq == 31 else f"Earlier conversation {seq}"), peer, "PUT")
            if preview:
                from io import BytesIO
                from PIL import Image, ImageDraw

                # Exercise actual Matrix room avatars, media uploads and inline thumbnails.
                board = Image.new("RGB", (432, 144), "#faf9fc")
                draw = ImageDraw.Draw(board)
                icons = [
                    ("#efe5fc", "#925cce", [(25, 72), (112, 28), (92, 102), (48, 113)]),
                    ("#e5f4e4", "#559a67", [(28, 104), (46, 49), (112, 30), (95, 92)]),
                    ("#fff1d9", "#e7a639", [(72, 22), (122, 72), (72, 122), (22, 72)]),
                ]
                def upload(image):
                    output = BytesIO()
                    image.save(output, format="PNG")
                    request = Request(f"http://127.0.0.1:{port}/_matrix/media/v3/upload",
                                      output.getvalue(), {"Content-Type":"image/png", "Authorization":f"Bearer {token}"})
                    with urlopen(request, timeout=15) as result:
                        return json.load(result)["content_uri"]
                for i, (background, ink, polygon) in enumerate(icons):
                    draw.rounded_rectangle((i*144+3, 3, (i+1)*144-3, 141), radius=20, fill=background)
                    draw.polygon([(x+i*144,y) for x,y in polygon], fill=ink)
                avatar = upload(board.crop((0,0,144,144)))
                api(base, f"rooms/{room}/state/m.room.avatar", {"url":avatar}, token, "PUT")
                for account, user, name in [(token,"probe","Mira Chen"), (peer,"peer","Jon Bell")]:
                    api(base, f"profile/@{user}:localhost/displayname", {"displayname": name}, account, "PUT")
                for index, (account, body) in enumerate([
                        (token, "I added the first round of room icons to the design file."),
                        (peer, "The folded one reads well at small sizes."),
                        (token, "I’ll add that version to the set.")]):
                    api(base, f"rooms/{room}/send/m.room.message/preview{index}",
                        dict(msgtype="m.text", body=body), account, "PUT")
                    if index == 0:
                        uri = upload(board)
                        image_event = api(base, f"rooms/{room}/send/m.room.message/preview-image",
                            {"msgtype":"m.image","body":"Room icon studies","url":uri,
                             "info":{"mimetype":"image/png","w":432,"h":144}},token,"PUT")["event_id"]
                        api(base, f"rooms/{room}/send/m.reaction/preview-reaction",
                            {"m.relates_to":{"rel_type":"m.annotation","event_id":image_event,"key":"👍"}},peer,"PUT")
                for name in ("Product", "Sprint", "Community"):
                    api(base, "createRoom", {"name": name}, token)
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
            source = os.environ.get("MATRIX_TEST_DICTIONARY")
            if source:
                from shutil import copyfile
                dictionaries = Path(directory, "enchant/hunspell")
                dictionaries.mkdir(parents=True)
                for ext in ("aff", "dic"):
                    copyfile(Path(source, f"en_US.{ext}"), dictionaries / f"en_US.{ext}")
            env = dict(os.environ, PATH=directory + os.pathsep + os.environ["PATH"], MATRIX_TEST_USER="probe", MATRIX_TEST_PASSWORD=password,
                       MATRIX_TEST_PORT=str(port), MATRIX_TEST_ROOM_NAME=title, MATRIX_TEST_ROOM=room, MATRIX_TEST_EVENT=event,
                       MATRIX_TEST_QUERY="feasibility", MATRIX_TEST_SECOND_PASSWORD=peer_password,
                       XDG_DATA_HOME=str(Path(directory, "app-data")),
                       XDG_CONFIG_HOME=directory, XDG_CACHE_HOME=directory)
            if os.environ.get("MATRIX_TEST_HISTORY"):
                env["MATRIX_TEST_ACTIVITY_ROOM"] = second_room
            # The outage test owns this second process so it can stop and restart it.
            if not demo and total == 1 and (not any("::" in arg for arg in args) or any("independent_servers" in arg for arg in args)):
                other = Path(directory, "secondary")
                other.mkdir()
                subprocess.run(["synapse_homeserver", "--server-name", "secondary.test",
                                "--config-path", "homeserver.yaml", "--generate-config", "--report-stats=no"],
                               cwd=other, check=True, stdout=subprocess.DEVNULL)
                secondary_config = other / "homeserver.yaml"
                cfg = yaml.safe_load(secondary_config.read_text())
                with socket.socket() as sock:
                    sock.bind(("127.0.0.1", 0))
                    secondary_port = sock.getsockname()[1]
                cfg.update(listeners=[dict(port=secondary_port, type="http", bind_addresses=["127.0.0.1"],
                                           resources=[dict(names=["client"])])],
                           enable_registration=True, enable_registration_without_verification=True,
                           trusted_key_servers=[], federation_domain_whitelist=[])
                secondary_config.write_text(yaml.safe_dump(cfg))
                env.update(MATRIX_TEST_SECOND_DIR=str(other), MATRIX_TEST_SECOND_PORT=str(secondary_port))
            if demo:
                print(f"Demo homeserver: http://127.0.0.1:{port}\n"
                      f"Username: probe   Password: {password}\n"
                      f"Username: peer    Password: {peer_password}", flush=True)
                # The isolated keyring uses its own runtime directory.
                display = env.get("WAYLAND_DISPLAY")
                if display and not os.path.isabs(display):
                    env["WAYLAND_DISPLAY"] = os.path.join(os.environ["XDG_RUNTIME_DIR"], display)
            subprocess.run([executable, *args], env=env, check=True, timeout=None if demo else 240)
        finally:
            cas.shutdown()
            cas.server_close()
            proc.terminate()
            proc.wait(timeout=20)


if __name__ == "__main__":
    args = sys.argv[1:]
    demo = args[:1] == ["--demo"]
    if demo:
        args = args[1:]
    run(str(Path(args[0]).resolve()), args[1:], demo)
