#!/usr/bin/env python3
"""The release's App ID and Developer ID provisioning profile, through the App Store Connect API (ARCHITECTURE.md,
"Releases"), in place of the developer portal's pages. The app's Keychain access group is an entitlement only a
profile grants, and a release is signed with Developer ID, so its profile is a Developer ID one for the App ID
dev.hviid.VoxNubis. Every profile grants the team's Keychain groups, so the App ID needs no capability; the login item
helper is signed with the certificate alone, and needs neither an App ID nor a profile. Standard library and openssl
only, so it runs on the Mac as it is. The API calls are adapted from Verso's ios/appstore.py.

    mac/release-profile.py check    what the team has: the App ID, its Developer ID profiles, the Developer ID
                                    Application certificates; reads, changes nothing
    mac/release-profile.py make     registers the App ID where it is missing, and makes a Developer ID profile for it
                                    with the team's Developer ID Application certificates, saved as
                                    mac/build/release-profile/VoxNubis.provisionprofile, then says how to give it to
                                    the release workflow (the MAC_APP_PROFILE secret)

It reads the API key as mac/dev-app.sh does: ASC_KEY_ID and ASC_ISSUER_ID from the environment or the git-ignored
mac/.env.local, the key from ASC_KEY_FILE, else ~/.appstoreconnect/private_keys/AuthKey_<ASC_KEY_ID>.p8. Making the
profile needs a key whose role may manage profiles (Admin, or Developer with access to Certificates, Identifiers &
Profiles); the API refuses otherwise, and the developer portal is the way (the release skill).
"""
import base64
import json
import os
import subprocess
import sys
import time
import urllib.error
import urllib.parse
import urllib.request
from pathlib import Path

MAC = Path(__file__).resolve().parent
API = "https://api.appstoreconnect.apple.com"
BUNDLE_ID = "dev.hviid.VoxNubis"
APP_NAME = "Vox Nubis"
PROFILE_NAME = "Vox Nubis Developer ID"
SAVED = MAC / "build/release-profile/VoxNubis.provisionprofile"
CERTIFICATE_TYPES = ("DEVELOPER_ID_APPLICATION", "DEVELOPER_ID_APPLICATION_G2")


def environment():
    """ASC_KEY_ID and ASC_ISSUER_ID from the environment, else from mac/.env.local (KEY=value lines)."""
    values = {}
    local = MAC / ".env.local"
    if local.is_file():
        for line in local.read_text().splitlines():
            key, _, value = line.partition("=")
            if key.strip() in ("ASC_KEY_ID", "ASC_ISSUER_ID", "ASC_KEY_FILE"):
                values[key.strip()] = value.strip().strip('"').strip("'")
    values.update({key: os.environ[key] for key in ("ASC_KEY_ID", "ASC_ISSUER_ID", "ASC_KEY_FILE") if key in os.environ})
    return values


def token():
    values = environment()
    key_id, issuer = values.get("ASC_KEY_ID"), values.get("ASC_ISSUER_ID")
    if not key_id or not issuer:
        sys.exit("ASC_KEY_ID and ASC_ISSUER_ID are needed (the environment, or mac/.env.local)")
    key = Path(values.get("ASC_KEY_FILE") or Path.home() / f".appstoreconnect/private_keys/AuthKey_{key_id}.p8")
    if not key.is_file():
        sys.exit(f"no API key at {key}")

    def encoded(value):
        raw = value if isinstance(value, bytes) else json.dumps(value, separators=(",", ":")).encode()
        return base64.urlsafe_b64encode(raw).rstrip(b"=").decode()

    now = int(time.time())
    signing = encoded({"alg": "ES256", "kid": key_id, "typ": "JWT"}) + "." + encoded(
        {"iss": issuer, "iat": now, "exp": now + 1200, "aud": "appstoreconnect-v1"})
    der = subprocess.run(["openssl", "dgst", "-sha256", "-sign", str(key)], input=signing.encode(),
                         capture_output=True, check=True).stdout
    # openssl gives the signature as DER (a sequence of r and s); a JWT carries the two numbers, 32 bytes each.
    numbers, at = [], 2 + (1 if der[1] & 0x80 else 0)
    for _ in range(2):
        length = der[at + 1]
        numbers.append(int.from_bytes(der[at + 2:at + 2 + length], "big").to_bytes(32, "big"))
        at += 2 + length
    return signing + "." + encoded(b"".join(numbers))


class Connect:
    def __init__(self):
        self.token = token()

    def call(self, method, path, body=None, params=None):
        url = path if path.startswith("http") else API + path
        if params:
            url += "?" + urllib.parse.urlencode(params)
        request = urllib.request.Request(url, method=method, data=json.dumps(body).encode() if body else None,
                                         headers={"Authorization": f"Bearer {self.token}",
                                                  "Content-Type": "application/json"})
        try:
            with urllib.request.urlopen(request, timeout=60) as response:
                raw = response.read()
                return json.loads(raw) if raw else None
        except urllib.error.HTTPError as error:
            detail = error.read().decode(errors="replace")
            try:
                detail = "; ".join(f"{item.get('title')}: {item.get('detail')}" for item in json.loads(detail)["errors"])
            except (ValueError, KeyError, AttributeError):
                pass
            raise RuntimeError(f"{method} {path}: {error.code} {detail}") from None

    def all(self, path, **params):
        """Every item of a list, page by page."""
        items, answer = [], self.call("GET", path, params=params or None)
        while True:
            items += answer.get("data") or []
            following = (answer.get("links") or {}).get("next")
            if not following:
                return items
            answer = self.call("GET", following)

    def create(self, kind, attributes, relationships=None):
        data = {"type": kind, "attributes": attributes}
        if relationships:
            data["relationships"] = relationships
        return self.call("POST", f"/v1/{kind}", {"data": data})["data"]


def bundle_id(connect):
    found = [item for item in connect.all("/v1/bundleIds", **{"filter[identifier]": BUNDLE_ID})
             if item["attributes"]["identifier"] == BUNDLE_ID]
    return found[0] if found else None


def certificates(connect):
    """The team's Developer ID Application certificates that have not expired."""
    found = connect.all("/v1/certificates", **{"filter[certificateType]": ",".join(CERTIFICATE_TYPES)})
    now = time.strftime("%Y-%m-%dT%H:%M:%S", time.gmtime())
    return [item for item in found if (item["attributes"].get("expirationDate") or "9") > now]


def profiles(connect, app):
    found = connect.all(f"/v1/bundleIds/{app['id']}/profiles")
    return [item for item in found if item["attributes"].get("profileType") == "MAC_APP_DIRECT"]


def check():
    connect = Connect()
    app = bundle_id(connect)
    if app:
        print(f"App ID {BUNDLE_ID}: registered ({app['attributes'].get('platform')}, {app['attributes'].get('name')})")
    else:
        print(f"App ID {BUNDLE_ID}: not registered (make registers it)")
    found = certificates(connect)
    print(f"Developer ID Application certificates: {len(found)}")
    for item in found:
        attributes = item["attributes"]
        print(f"  {attributes.get('name')} ({attributes.get('certificateType')}), until {attributes.get('expirationDate')}")
    if app:
        made = profiles(connect, app)
        print(f"Developer ID profiles for {BUNDLE_ID}: {len(made)}")
        for item in made:
            attributes = item["attributes"]
            print(f"  \"{attributes.get('name')}\" ({attributes.get('profileState')}), until {attributes.get('expirationDate')}")
    return 0


def make():
    connect = Connect()
    app = bundle_id(connect)
    if app is None:
        app = connect.create("bundleIds", {"identifier": BUNDLE_ID, "name": APP_NAME, "platform": "MAC_OS"})
        print(f"registered the App ID {BUNDLE_ID}")
    else:
        print(f"the App ID {BUNDLE_ID} is registered already")
    found = certificates(connect)
    if not found:
        sys.exit("the team has no Developer ID Application certificate: only the Account Holder can make one, in the "
                 "developer portal (the release skill)")
    try:
        profile = connect.create("profiles", {"name": PROFILE_NAME, "profileType": "MAC_APP_DIRECT"}, {
            "bundleId": {"data": {"type": "bundleIds", "id": app["id"]}},
            "certificates": {"data": [{"type": "certificates", "id": item["id"]} for item in found]},
        })
    except RuntimeError as error:
        sys.exit(f"Apple refused the profile ({error}): the API key's role may not make Developer ID profiles. The App "
                 f"ID {BUNDLE_ID} is registered; make the profile in the developer portal (the release skill)")
    attributes = profile["attributes"]
    SAVED.parent.mkdir(parents=True, exist_ok=True)
    SAVED.write_bytes(base64.b64decode(attributes["profileContent"]))
    print(f"made the profile \"{attributes['name']}\" (Developer ID, {attributes.get('uuid')}), until "
          f"{attributes.get('expirationDate')}, saved as {SAVED.relative_to(MAC.parent)}")
    print("Give it to the release workflow:")
    print(f"  base64 -i {SAVED.relative_to(MAC.parent)} | gh secret set MAC_APP_PROFILE -R jakobhviid/vox-nubis")
    return 0


if __name__ == "__main__":
    command = sys.argv[1] if len(sys.argv) == 2 else ""
    if command not in ("check", "make"):
        sys.exit(__doc__)
    try:
        sys.exit(check() if command == "check" else make())
    except RuntimeError as error:
        sys.exit(f"mac/release-profile.py: {error}")
