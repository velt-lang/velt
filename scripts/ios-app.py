#!/usr/bin/env python3
"""Makes an app of a program for the iOS simulator and runs it there (a Mac with Xcode).

  scripts/ios-app.py <program> <app directory> [--id ID]
  scripts/ios-app.py <program> <app directory> --run <device> [--until TEXT] [--seconds N]
                     [--screenshot FILE.png] [--color R,G,B]

An app is a directory with the program and an Info.plist
(developer.apple.com/documentation/bundleresources). The simulator asks for no signature beyond the
one the linker writes. With --run it is installed on the device (a booted simulator's UDID, or
`booted`) and started; what it prints is passed on. Once it printed TEXT, the screen is kept in
FILE.png, its middle has to have the colour R,G,B, and the app is ended. Exit code 1 when TEXT didn't
come within N seconds (30) or the colour is another one.
"""

import argparse
import os
import pathlib
import plistlib
import shutil
import subprocess
import sys
import tempfile
import threading
import time


# The oldest iOS programs run on (velt_common's `target::IOS_OLDEST`).
OLDEST = "17.4"


def info(name, identifier):
    return {
        "CFBundleDevelopmentRegion": "en",
        "CFBundleExecutable": name,
        "CFBundleIdentifier": identifier,
        "CFBundleInfoDictionaryVersion": "6.0",
        "CFBundleName": name,
        "CFBundlePackageType": "APPL",
        "CFBundleShortVersionString": "1.0",
        "CFBundleSupportedPlatforms": ["iPhoneSimulator"],
        "CFBundleVersion": "1",
        "LSRequiresIPhoneOS": True,
        "MinimumOSVersion": OLDEST,
        "UIApplicationSceneManifest": {"UIApplicationSupportsMultipleScenes": False},
        "UIDeviceFamily": [1, 2],
        # Without one the app runs in the letterbox of an old phone's screen.
        "UILaunchScreen": {},
    }


def bundle(program, app, identifier):
    shutil.rmtree(app, ignore_errors=True)
    app.mkdir(parents=True)
    name = app.stem
    shutil.copy2(program, app / name)
    (app / "Info.plist").write_bytes(plistlib.dumps(info(name, identifier)))


def simctl(*args, **more):
    return subprocess.run(["xcrun", "simctl", *args], check=True, **more)


def middle(screenshot):
    """The red, green and blue of the picture's middle."""
    with tempfile.TemporaryDirectory() as work:
        bmp = pathlib.Path(work, "screen.bmp")
        convert = ["sips", "-s", "format", "bmp", str(screenshot), "--out", str(bmp)]
        subprocess.run(convert, check=True, stdout=subprocess.DEVNULL)
        data = bmp.read_bytes()
    number = lambda at, size: int.from_bytes(data[at : at + size], "little", signed=True)
    start, width, height, bits = number(10, 4), number(18, 4), abs(number(22, 4)), number(28, 2)
    row = (width * bits + 31) // 32 * 4
    at = start + height // 2 * row + width // 2 * (bits // 8)
    blue, green, red = data[at : at + 3]
    return red, green, blue


def run(app, identifier, args):
    simctl("install", args.run, str(app))
    command = ["xcrun", "simctl", "launch", "--console-pty", "--terminate-running-process"]
    child = subprocess.Popen(
        [*command, args.run, identifier],
        stdin=subprocess.DEVNULL,
        stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT,
        text=True,
        errors="replace",
    )
    said = threading.Event()

    def pass_on():
        for line in child.stdout:
            print("  " + line.rstrip(), flush=True)
            if args.until and args.until in line:
                said.set()

    reader = threading.Thread(target=pass_on, daemon=True)
    reader.start()
    failed = []
    if not said.wait(args.seconds) and args.until:
        failed.append(f"`{args.until}` didn't come within {args.seconds} s")
    # What it painted last is on the screen a few frames later.
    time.sleep(2)
    if child.poll() is not None:
        failed.append(f"the app ended by itself ({child.returncode})")
    if args.screenshot:
        simctl("io", args.run, "screenshot", args.screenshot)
        if args.color:
            wanted = tuple(int(part) for part in args.color.split(","))
            found = middle(args.screenshot)
            print("the middle of the screen:", found, flush=True)
            # Screens have colour profiles of their own.
            if any(abs(a - b) > 40 for a, b in zip(found, wanted)):
                failed.append(f"the middle is {found}, not {wanted}")
    subprocess.run(["xcrun", "simctl", "terminate", args.run, identifier], check=False)
    try:
        child.wait(10)
    except subprocess.TimeoutExpired:
        child.kill()
    return failed


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("program", type=pathlib.Path)
    parser.add_argument("app", type=pathlib.Path, help="the directory to write, `Name.app`")
    parser.add_argument("--id", help="the app's identifier (org.example.<name>)")
    parser.add_argument("--run", metavar="DEVICE")
    parser.add_argument("--until", default="")
    parser.add_argument("--seconds", type=int, default=30)
    parser.add_argument("--screenshot")
    parser.add_argument("--color")
    args = parser.parse_args()
    if args.app.suffix != ".app":
        sys.exit("the app's directory ends with `.app`")
    identifier = args.id or f"org.example.{args.app.stem.lower()}"
    bundle(args.program, args.app, identifier)
    print("made", args.app, os.listdir(args.app), flush=True)
    failed = run(args.app, identifier, args) if args.run else []
    for why in failed:
        print("FAILED", why, file=sys.stderr)
    sys.exit(1 if failed else 0)


if __name__ == "__main__":
    main()
