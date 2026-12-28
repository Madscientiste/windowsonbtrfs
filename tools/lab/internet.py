"""The only way from a lab VM to the internet: a web proxy for one connection, on stdin and stdout.
QEMU starts it for each connection (INTERNET=1 in vm.sh). It opens web ports on public addresses, and refuses
private networks and this computer itself, so a VM can't reach what else runs here."""
import ipaddress
import os
import re
import select
import socket
import sys
from urllib.parse import urlsplit


def own_addresses():
    """Every address of this computer, public ones too."""
    table = open("/proc/net/fib_trie").read()
    own = set(re.findall(r"\|-- (\S+)\n\s+/32 host LOCAL", table))
    for line in open("/proc/net/if_inet6"):
        own.add(ipaddress.IPv6Address(int(line.split()[0], 16)).compressed)
    return own


def connect(host, port):
    if port not in (80, 443):
        raise PermissionError(port)
    own = own_addresses()
    error = OSError("no address")
    for family, kind, proto, _, address in socket.getaddrinfo(host, port, type=socket.SOCK_STREAM):
        ip = ipaddress.ip_address(address[0])
        ip = getattr(ip, "ipv4_mapped", None) or ip
        # an IPv6 network's other addresses can be this computer's too
        if not ip.is_global or ip.is_multicast or ip.compressed in own or (ip.version == 6 and own_network(ip, own)):
            raise PermissionError(host)
        try:
            s = socket.socket(family, kind, proto)
            s.settimeout(10)
            s.connect(address) # the address that was checked, so a second lookup can't change it
            s.settimeout(None)
            return s
        except OSError as e:
            error = e
    raise error


def own_network(ip, own):
    return any(ip in ipaddress.ip_network(f"{o}/64", strict=False) for o in own if ":" in o)


def send(data):
    while data:
        data = data[os.write(1, data):]


def main():
    head = b""
    while b"\r\n\r\n" not in head:
        part = os.read(0, 65536)
        if not part or len(head) > 65536:
            return
        head += part
    head, rest = head.split(b"\r\n\r\n", 1)
    lines = head.decode("latin-1").split("\r\n")
    method, target, version = lines[0].split(" ", 2)
    try:
        if method == "CONNECT":
            url = urlsplit("//" + target)
            server = connect(url.hostname, url.port)
            send(b"HTTP/1.1 200 OK\r\n\r\n")
            server.sendall(rest)
        else:
            url = urlsplit(target)
            if url.scheme != "http":
                raise PermissionError(target)
            server = connect(url.hostname, url.port or 80)
            path = (url.path or "/") + ("?" + url.query if url.query else "")
            # one request per connection, so the next one can't go to another server unchecked
            keep = [x for x in lines[1:] if x.split(":")[0].lower() not in ("connection", "proxy-connection")]
            request = "\r\n".join([f"{method} {path} {version}", *keep, "Connection: close"])
            server.sendall(request.encode("latin-1") + b"\r\n\r\n" + rest)
    except PermissionError:
        send(b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
        return
    except OSError:
        send(b"HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
        return
    guest_open = True
    while True:
        ready, _, _ = select.select([server] + ([0] if guest_open else []), [], [])
        if server in ready:
            data = server.recv(65536)
            if not data:
                return
            send(data)
        if 0 in ready:
            data = os.read(0, 65536)
            if data:
                server.sendall(data)
            else:
                guest_open = False
                server.shutdown(socket.SHUT_WR)


try:
    main()
except (OSError, ValueError):
    sys.exit(1)
