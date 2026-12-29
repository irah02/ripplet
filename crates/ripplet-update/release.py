#!/usr/bin/env python3
"""Makes the signed update.json that apps with ripplet-update look for.

    release.py keygen KEY.pem              makes a key; prints its public half
    release.py check VERSION               fails unless everything says VERSION
    release.py notes VERSION               prints its part of CHANGELOG.md
    release.py sign VERSION FOLDER SYSTEM=FILE...
                                           writes FOLDER/update.json

Run it in the folder that holds CHANGELOG.md and Cargo.toml. `sign` takes the
key's text from the variable UPDATE_KEY. A SYSTEM is linux-x86_64,
windows-x86_64, macos-aarch64 and so on; each FILE is in FOLDER.
Needs OpenSSL 3.
"""

import hashlib
import json
import os
import pathlib
import re
import subprocess
import sys
import tempfile


def openssl(*args):
    return subprocess.run(["openssl", *map(str, args)], check=True, stdout=subprocess.PIPE).stdout


def keygen(path):
    path = pathlib.Path(path)
    try:
        path.touch(mode=0o600, exist_ok=False)
    except FileExistsError:
        sys.exit(f"{path} is there already; a lost key can't be made again, so it isn't replaced")
    path.write_bytes(openssl("genpkey", "-algorithm", "ed25519"))
    print(f"The private key is in {path}. Keep a copy somewhere safe, and never publish it.")
    print("The public key, for ripplet_update::key:")
    print(openssl("pkey", "-in", path, "-pubout", "-outform", "DER")[-32:].hex())


def notes(version):
    found = []
    inside = False
    for line in pathlib.Path("CHANGELOG.md").read_text(encoding="utf-8").splitlines():
        if line.startswith("## "):
            inside = line[3:].split()[:1] == [version]
        elif inside:
            found.append(line)
    text = "\n".join(found).strip()
    if not text:
        sys.exit(f"CHANGELOG.md has no section for {version}")
    return text


def check(version):
    if not re.fullmatch(r"\d+\.\d+\.\d+", version):
        sys.exit(f"{version} isn't three numbers, so no app would see it as newer")
    notes(version)
    cargo = re.search(r'^version = "(.*)"', pathlib.Path("Cargo.toml").read_text(encoding="utf-8"), re.M)
    if cargo and cargo.group(1) != version:
        sys.exit(f"The release is {version}, but Cargo.toml says {cargo.group(1)}")
    plist = pathlib.Path("packaging/Info.plist")
    if plist.exists():
        for found in re.findall(r"Version</key>\s*<string>(\d+\.\d+\.\d+)<", plist.read_text(encoding="utf-8")):
            if found != version:
                sys.exit(f"The release is {version}, but {plist} says {found}")


def sign(version, folder, *files):
    if not files:
        sys.exit("Name the files: linux-x86_64=App.AppImage ...")
    folder = pathlib.Path(folder)
    listed = []
    for system, name in (f.split("=", 1) for f in files):
        if not re.fullmatch(r"[A-Za-z0-9._-]+", name):
            sys.exit(f"{name}: apps accept only letters, digits, '.', '_' and '-' in a file name")
        data = (folder / name).read_bytes()
        listed.append({"system": system, "name": name, "size": len(data), "sha256": hashlib.sha256(data).hexdigest()})
    text = json.dumps({"version": version, "notes": notes(version), "files": listed}, ensure_ascii=False)
    with tempfile.TemporaryDirectory() as private:
        key, message = pathlib.Path(private, "key"), pathlib.Path(private, "message")
        key.touch(mode=0o600)
        key.write_text(os.environ["UPDATE_KEY"].strip() + "\n")
        message.write_bytes(text.encode())
        signature = openssl("pkeyutl", "-sign", "-rawin", "-inkey", key, "-in", message)
    (folder / "update.json").write_text(json.dumps({"signed": text, "signature": signature.hex()}), encoding="utf-8")


if __name__ == "__main__":
    try:
        if sys.argv[1] == "notes":
            print(notes(sys.argv[2]))
        else:
            {"keygen": keygen, "check": check, "sign": sign}[sys.argv[1]](*sys.argv[2:])
    except (IndexError, KeyError, TypeError) as error:
        sys.exit(__doc__ if error.args != ("UPDATE_KEY",) else "The variable UPDATE_KEY is missing")
