"""Run the browser sign-in test against isolated PostgreSQL, MAS and Synapse."""
from contextlib import ExitStack
from http.cookiejar import CookieJar
import os
from pathlib import Path
import re
import secrets
import socket
import subprocess
import sys
import tempfile
import time
from urllib.parse import urlencode, urlsplit
from urllib.request import HTTPCookieProcessor, build_opener, urlopen

import yaml


def browser(url):
    issuer = os.environ["MATRIX_TEST_ISSUER"]
    opener = build_opener(HTTPCookieProcessor(CookieJar()))
    response = opener.open(url, timeout=15)
    for _ in range(5):
        if not response.url.startswith(issuer):
            assert urlsplit(response.url).hostname in ("localhost", "127.0.0.1")
            return
        body = response.read().decode()
        csrf = re.search(r'name="csrf" value="([^"]+)"', body)
        if not csrf:
            raise RuntimeError("Unexpected MAS page " + urlsplit(response.url).path)
        fields = {"csrf": csrf[1]}
        if 'name="password"' in body:
            fields.update(username="ssofixture", password=os.environ["MATRIX_TEST_PASSWORD"])
        response = opener.open(response.url, urlencode(fields).encode(), timeout=15)
    raise RuntimeError("MAS browser flow exceeded expected page count")


def port():
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        return sock.getsockname()[1]


def ready(url, process):
    for _ in range(150):
        try:
            with urlopen(url, timeout=1):
                return
        except OSError:
            if process.poll() is not None:
                raise RuntimeError("Service exited during startup")
            time.sleep(.2)
    raise RuntimeError("Service startup timeout")


def stop(process):
    process.terminate()
    process.wait(timeout=15)


def run(binary):
    mas = Path(os.environ["MATRIX_TEST_MAS"]).resolve()
    pg = Path(os.environ["MATRIX_TEST_PG_BIN"]).resolve()
    with tempfile.TemporaryDirectory() as tmp, ExitStack() as stack:
        root = Path(tmp)
        hs_port, mas_port, pg_port = port(), port(), port()
        issuer = f"https://127.0.0.1:{mas_port}/"
        backend_port = port()
        internal = f"http://127.0.0.1:{backend_port}/"
        # Trust this CA only in the disposable browser/client process.
        subprocess.run(["openssl", "req", "-x509", "-newkey", "rsa:2048", "-nodes", "-days", "1",
                        "-subj", "/CN=Matrix fixture CA", "-addext", "basicConstraints=critical,CA:TRUE",
                        "-addext", "keyUsage=critical,keyCertSign,cRLSign", "-addext", "subjectKeyIdentifier=hash", "-keyout", "ca.key", "-out", "ca.pem"],
                       cwd=root, check=True, stderr=subprocess.DEVNULL)
        subprocess.run(["openssl", "req", "-newkey", "rsa:2048", "-nodes", "-subj", "/CN=localhost",
                        "-keyout", "server.key", "-out", "server.csr"], cwd=root, check=True, stderr=subprocess.DEVNULL)
        (root / "extensions").write_text("subjectAltName=IP:127.0.0.1\nextendedKeyUsage=serverAuth\nauthorityKeyIdentifier=keyid:always\n")
        subprocess.run(["openssl", "x509", "-req", "-in", "server.csr", "-CA", "ca.pem", "-CAkey", "ca.key",
                        "-CAcreateserial", "-days", "1", "-extfile", "extensions", "-out", "server.pem"], cwd=root, check=True)
        server = f"http://127.0.0.1:{hs_port}/"
        password = secrets.token_urlsafe()
        env = dict(os.environ, LD_LIBRARY_PATH=str(pg.parent / "lib"))
        subprocess.run([pg / "initdb", "-D", root / "pg", "--no-locale", "--encoding=UTF8",
                        "--auth=trust"], env=env, check=True, stdout=subprocess.DEVNULL)
        # Only the test owner can reach the PostgreSQL socket.
        subprocess.run([pg / "pg_ctl", "-D", root / "pg", "-l", root / "pg.log",
                        "-o", f"-k {root} -p {pg_port} -c listen_addresses=''", "-w", "start"],
                       env=env, check=True)
        stack.callback(subprocess.run, [pg / "pg_ctl", "-D", root / "pg", "-m", "immediate", "-w", "stop"], env=env)
        config = yaml.safe_load(subprocess.check_output([mas, "config", "generate"]))
        config["database"]["uri"] = f"postgresql:///postgres?host={root}&port={pg_port}"
        web = config["http"]["listeners"][0]
        web["binds"] = [{"address": f"127.0.0.1:{mas_port}"}]
        internal_listener = dict(name="internal", resources=web["resources"], binds=[{"address": f"127.0.0.1:{backend_port}"}])
        web["tls"] = dict(certificate_file=str(root / "server.pem"), key_file=str(root / "server.key"))
        config["http"].update(listeners=[web, internal_listener], public_base=issuer, issuer=issuer)
        config["matrix"].update(homeserver="localhost", endpoint=server)
        mas_config = root / "mas.yaml"
        mas_config.write_text(yaml.safe_dump(config))
        m = subprocess.Popen([mas, "server", "--config", mas_config], cwd=mas.parent)
        stack.callback(stop, m)
        ready(internal + ".well-known/openid-configuration", m)
        hs_config = root / "hs.yaml"
        subprocess.run(["synapse_homeserver", "--server-name", "localhost", "-c", hs_config,
                        "--generate-config", "--report-stats=no"], cwd=root, check=True)
        hs = yaml.safe_load(hs_config.read_text())
        hs.update(public_baseurl=server, trusted_key_servers=[], federation_domain_whitelist=[],
                  matrix_authentication_service=dict(enabled=True, endpoint=internal, secret=config["matrix"]["secret"]),
                  listeners=[dict(port=hs_port, type="http", bind_addresses=["127.0.0.1"],
                                  resources=[dict(names=["client"])])])
        hs_config.write_text(yaml.safe_dump(hs))
        h = subprocess.Popen(["synapse_homeserver", "-c", hs_config], cwd=root)
        stack.callback(stop, h)
        ready(server + "_matrix/client/versions", h)
        subprocess.run([mas, "manage", "register-user", "--config", mas_config, "--yes",
                        "ssofixture", "--password", password], cwd=mas.parent, check=True)
        data = root / "app-data"
        apps = data / "applications"
        apps.mkdir(parents=True)
        (apps / "fixture.desktop").write_text("[Desktop Entry]\nType=Application\nName=Disposable browser\n"
            f'Exec="{sys.executable}" "{Path(__file__).resolve()}" --browser %u\nMimeType=x-scheme-handler/https;\n')
        (root / "mimeapps.list").write_text("[Default Applications]\nx-scheme-handler/https=fixture.desktop\n")
        env = dict(os.environ, SSL_CERT_FILE=str(root / "ca.pem"), MATRIX_TEST_ISSUER=issuer, MATRIX_TEST_PORT=str(hs_port),
                   MATRIX_TEST_PASSWORD=password, MATRIX_NATIVE_CLIENT_URI="https://client.example.invalid/",
                   XDG_CONFIG_HOME=tmp, XDG_DATA_HOME=str(data), XDG_CACHE_HOME=tmp)
        subprocess.run(["dbus-run-session", "--", "tests/isolated-keyring.sh", binary, "--ignored",
                        "session::tests::browser_sso", "--nocapture"], env=env, timeout=80, check=True)


if __name__ == "__main__":
    if sys.argv[1] == "--browser":
        browser(sys.argv[2])
    else:
        run(sys.argv[1])
