//! Temporary probe (#2327): print what `urllib` sends for an address `ureq`
//! would change. It fails on purpose, so the hosted log shows the output.
//! Removed after one run.
use std::process::Command;

const PROBE: &str = r#"
import os, socket, ssl, subprocess, tempfile, threading, urllib.request

folder = tempfile.mkdtemp()
cert, key = folder + "/c.pem", folder + "/k.pem"
subprocess.run(["openssl", "req", "-x509", "-newkey", "rsa:2048", "-nodes", "-days", "1", "-subj", "/CN=localhost",
                "-addext", "subjectAltName=IP:127.0.0.1", "-addext", "basicConstraints=critical,CA:FALSE",
                "-keyout", key, "-out", cert], check=True, capture_output=True)
context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
context.load_cert_chain(cert, key)
os.environ["SSL_CERT_FILE"] = cert
OK = b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nhi"

def head(link):
    data = b""
    while b"\r\n\r\n" not in data:
        part = link.recv(4096)
        if not part:
            break
        data += part
    return data

def serve(seen, tls, tunnel):
    server = socket.socket()
    server.bind(("127.0.0.1", 0))
    server.listen()
    def run():
        link, _ = server.accept()
        try:
            if tunnel:
                seen.append(head(link))
                link.sendall(b"HTTP/1.1 200 OK\r\n\r\n")
            if tls:
                link = context.wrap_socket(link, server_side=True)
            seen.append(head(link))
            link.sendall(OK)
            link.close()
        except Exception as error:
            seen.append(repr(error).encode())
    threading.Thread(target=run, daemon=True).start()
    return server.getsockname()[1]

PATH = "/a/../b/./c/{x}^`|\\\"<>%2e?q='{y}'&r=%2F#frag{z}"

def case(name, scheme, how):
    seen = []
    tls = scheme == "https"
    port = serve(seen, tls, how == "tunnel")
    url = "%s://127.0.0.1:%d%s" % (scheme, port, PATH)
    if how != "direct":
        url = "%s://127.0.0.1:%d%s" % (scheme, 9, PATH)
        os.environ[scheme + "_proxy"] = "http://127.0.0.1:%d" % port
    try:
        request = urllib.request.Request(url, headers={"User-Agent": "probe"})
        got = urllib.request.build_opener().open(request, timeout=5).read()
    except Exception as error:
        got = "%s: %s" % (type(error).__name__, error)
    os.environ.pop(scheme + "_proxy", None)
    print("CASE", name, "->", got)
    for data in seen:
        print("  SENT", data)

case("direct-http", "http", "direct")
case("direct-https", "https", "direct")
case("proxy-http", "http", "proxy")
case("tunnel-https", "https", "tunnel")
"#;

#[test]
fn what_urllib_sends_for_an_address_ureq_changes() {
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
