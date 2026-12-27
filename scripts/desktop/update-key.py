#!/usr/bin/env python3
"""Prints the public half of the update key in ZACK_UPDATE_KEY, as ZACK_UPDATE_PUBLIC_KEY holds it."""
import base64
import os
import subprocess

seed = base64.b64decode(os.environ["ZACK_UPDATE_KEY"].strip(), validate=True)
if len(seed) != 32:
    raise SystemExit("ZACK_UPDATE_KEY is not the 32 bytes rune-update-sign keygen writes.")
# RFC 8410: an Ed25519 key in PKCS#8 is this prefix and the seed, and its public half ends the DER.
private = bytes.fromhex("302e020100300506032b657004220420") + seed
public = subprocess.run(["openssl", "pkey", "-inform", "DER", "-pubout", "-outform", "DER"],
                        input=private, capture_output=True, check=True).stdout
print(base64.b64encode(public[-32:]).decode())
