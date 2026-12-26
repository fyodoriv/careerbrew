//! Temporary probe (#2327): print what `urllib` sends through a proxy. It
//! fails on purpose, so the hosted log shows the output. Removed after one run.
use std::process::Command;

const PROBE: &str = r#"
import os, socket, ssl, subprocess, tempfile, threading, urllib.request

def serve(answers, seen, context=None):
    server = socket.socket()
    server.bind(("127.0.0.1", 0))
    server.listen()
    def run():
        for answer in answers:
            link, _ = server.accept()
            try:
                if context:
                    link = context.wrap_socket(link, server_side=True)
                data = b""
                while b"\r\n\r\n" not in data:
                    part = link.recv(4096)
                    if not part:
                        break
                    data += part
                seen.append(data)
                link.sendall(answer)
                link.close()
            except Exception as error:
                seen.append(repr(error).encode())
    threading.Thread(target=run, daemon=True).start()
    return server.getsockname()[1]

OK = b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nhi"
MOVED = b"HTTP/1.1 302 Found\r\nLocation: http://other.example.net/next\r\nContent-Length: 0\r\n\r\n"
folder = tempfile.mkdtemp()
cert, key = folder + "/c.pem", folder + "/k.pem"
subprocess.run(["openssl", "req", "-x509", "-newkey", "rsa:2048", "-nodes", "-days", "1", "-subj", "/CN=localhost",
                "-addext", "subjectAltName=IP:127.0.0.1", "-addext", "basicConstraints=critical,CA:FALSE",
                "-keyout", key, "-out", cert], check=True, capture_output=True)
context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
context.load_cert_chain(cert, key)
os.environ["SSL_CERT_FILE"] = cert

def case(name, url, setting, answers, tls=False, variable="http_proxy"):
    seen = []
    port = serve(answers, seen, context if tls else None)
    os.environ[variable] = setting.replace("PORT", str(port))
    try:
        opener = urllib.request.build_opener()
        request = urllib.request.Request(url, headers={"User-Agent": "probe"})
        got = opener.open(request, timeout=5).read()
    except Exception as error:
        got = "%s: %s" % (type(error).__name__, error)
    del os.environ[variable]
    print("CASE", name, "->", got)
    for data in seen:
        print("  SENT", data)

case("user", "http://someone@pages.example.net/plan?q=1#f", "http://127.0.0.1:PORT", [OK])
case("user-moved", "http://someone:pw@pages.example.net/plan", "http://u:p@127.0.0.1:PORT", [MOVED, OK])
case("user-https", "https://someone@pages.example.net/plan", "http://127.0.0.1:PORT", [OK], variable="https_proxy")
case("tls-proxy", "http://pages.example.net/plan", "https://u:p@127.0.0.1:PORT", [OK], tls=True)
case("tls-proxy-moved", "http://pages.example.net/plan", "https://127.0.0.1:PORT", [MOVED, OK], tls=True)
case("bad-name", "http://pages.example.net/plan", "http://[no:pe]:8080", [])
"#;

#[test]
fn what_urllib_sends_through_a_proxy() {
    let out = Command::new("python3")
        .args(["-I", "-c", PROBE])
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
        .output()
        .unwrap();
    panic!(
        "PROBE\n{}\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}
