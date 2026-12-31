#!/usr/bin/env python3
"""Signs a file as the tool minisign does, with a throwaway key. Only for tests: a real key has a password and stays with
the maintainer.
Usage: sign.py key KEY.pem            makes a key, and prints its public part
       sign.py sign KEY.pem FILE      writes FILE.minisig"""
import base64, hashlib, pathlib, subprocess, sys, tempfile

ID = b'lab-test'


def openssl(*args):
    return subprocess.run(['openssl', *args], check=True, capture_output=True).stdout


def signature(key, data):
    with tempfile.NamedTemporaryFile() as file:
        file.write(data)
        file.flush()
        return openssl('pkeyutl', '-sign', '-rawin', '-inkey', key, '-in', file.name)


def text(data):
    return base64.b64encode(data).decode()


command, key, *rest = sys.argv[1:]
if command == 'key':
    openssl('genpkey', '-algorithm', 'ed25519', '-out', key)
    # The key itself is the last 32 bytes.
    print(text(b'Ed' + ID + openssl('pkey', '-in', key, '-pubout', '-outform', 'DER')[-32:]))
else:
    note = pathlib.Path(rest[0])
    signed = signature(key, hashlib.blake2b(note.read_bytes()).digest())
    comment = 'a test'
    both = signature(key, signed + comment.encode())
    pathlib.Path(f'{note}.minisig').write_text(
        f'untrusted comment: a test\n{text(b"ED" + ID + signed)}\ntrusted comment: {comment}\n{text(both)}\n')
