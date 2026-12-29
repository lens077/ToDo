#!/usr/bin/env python3
"""Sign a built Virgo APK with the pinned long-term distribution identity.

Never print the password or place the private key in source control. Android SDK Build Tools and
the encrypted PKCS12 key must be available. The expected certificate is public release metadata.
"""
import argparse
import os
from pathlib import Path
import re
import subprocess

EXPECTED_PACKAGE = "com.sumery.virgo"
EXPECTED_CERT_SHA256 = "460de9f581b8bb41b2b571d10b53280ac9badd7bff4f5a1e95e461d089a539b5"
KEYCHAIN_SERVICE = "Sumery Virgo Android release signing"
ALIAS = "virgo-android-release"


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("input", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--version-code", type=int, required=True)
    parser.add_argument("--previous-version-code", type=int, required=True)
    args = parser.parse_args()
    if args.version_code <= args.previous_version_code:
        parser.error("release versionCode must increase")
    if not args.input.is_file() or args.output.exists() or args.input.resolve() == args.output.resolve():
        parser.error("input must exist and output must be a separate new file")
    sdk = Path(os.environ.get("ANDROID_HOME", str(Path.home() / "android/sdk")))
    tools = sdk / "build-tools/36.0.0"
    aapt = tools / "aapt"
    signer = tools / "apksigner"
    env = dict(os.environ)

    def public_badging(apk: Path) -> None:
        text = subprocess.check_output([str(aapt), "dump", "badging", str(apk)], text=True)
        package = re.search(r"package: name='([^']+)' versionCode='(\d+)'", text)
        if package is None or package.group(1) != EXPECTED_PACKAGE or int(package.group(2)) != args.version_code:
            raise SystemExit("APK package/versionCode mismatch")
        if "'arm64-v8a'" not in text:
            raise SystemExit("APK lacks arm64-v8a")

    public_badging(args.input)
    key = Path(env.get("VIRGO_ANDROID_KEYSTORE",
               str(Path.home() / "Library/Application Support/Sumery/Signing/Virgo/virgo-android-release.p12")))
    if not key.is_file():
        raise SystemExit("Long-term signing key unavailable; restore it from encrypted backup")
    if not env.get("VIRGO_ANDROID_STOREPASS"):
        result = subprocess.run(["security", "find-generic-password", "-s", KEYCHAIN_SERVICE,
                                 "-a", env.get("VIRGO_ANDROID_KEYCHAIN_ACCOUNT", "sumery"), "-w"], capture_output=True, text=True)
        if result.returncode:
            raise SystemExit("Signing password unavailable in Keychain")
        env["VIRGO_ANDROID_STOREPASS"] = result.stdout.strip()
    args.output.parent.mkdir(parents=True, exist_ok=True)
    temporary = args.output.with_name(args.output.name + ".signing-tmp")
    if temporary.exists():
        raise SystemExit("Temporary output already exists; inspect it first")
    try:
        subprocess.run([str(signer), "sign", "--ks", str(key), "--ks-key-alias", ALIAS,
                        "--ks-pass", "env:VIRGO_ANDROID_STOREPASS", "--key-pass", "env:VIRGO_ANDROID_STOREPASS",
                        "--v2-signing-enabled", "true", "--v3-signing-enabled", "true",
                        "--v4-signing-enabled", "false", "--out", str(temporary), str(args.input)],
                       env=env, check=True)
        verification = subprocess.check_output([str(signer), "verify", "--verbose", "--print-certs",
                                                 str(temporary)], text=True)
        certs = re.findall(r"certificate SHA-256 digest:\s*([0-9a-fA-F]+)", verification)
        if certs != [EXPECTED_CERT_SHA256] or "Verified using v2 scheme (APK Signature Scheme v2): true" not in verification:
            raise SystemExit("APK signing identity or scheme verification failed")
        public_badging(temporary)
        subprocess.run([str(tools / "zipalign"), "-c", "-P", "16", "4", str(temporary)], check=True)
        temporary.rename(args.output)
        print(f"Verified signed APK: {args.output}\nversionCode: {args.version_code}\ncertificate SHA256: {EXPECTED_CERT_SHA256}")
    finally:
        if temporary.exists():
            temporary.unlink()


if __name__ == "__main__":
    main()
