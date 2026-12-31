#!/usr/bin/env python3
"""Makes db.key and db.pem as sbctl does: RSA 4096, and a certificate that doesn't say what it is for.

Usage: key.py FOLDER"""

import datetime
import pathlib
import sys

from cryptography import x509
from cryptography.hazmat.primitives import hashes, serialization
from cryptography.hazmat.primitives.asymmetric import rsa

folder = pathlib.Path(sys.argv[1])
folder.mkdir(parents=True)
key = rsa.generate_private_key(65537, 4096)
name = x509.Name([x509.NameAttribute(x509.NameOID.COMMON_NAME, "Database Key")])
# Windows signs with no certificate from the future, and the clock of a VM can be some hours behind.
start = datetime.datetime.now() - datetime.timedelta(days=30)
certificate = (
    x509.CertificateBuilder()
    .subject_name(name)
    .issuer_name(name)
    .public_key(key.public_key())
    .serial_number(x509.random_serial_number())
    .not_valid_before(start)
    .not_valid_after(start + datetime.timedelta(days=5 * 365))
    .sign(key, hashes.SHA256())
)
text = serialization.Encoding.PEM
(folder / "db.pem").write_bytes(certificate.public_bytes(text))
(folder / "db.key").write_bytes(
    key.private_bytes(text, serialization.PrivateFormat.PKCS8, serialization.NoEncryption())
)
(folder / "db.key").chmod(0o600)
