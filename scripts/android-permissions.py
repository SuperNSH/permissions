import pathlib
import re
import subprocess
import sys
import time
import xml.etree.ElementTree as ET

PACKAGE = "dev.supernsh.permissions.demo"


def adb(*args, check=True):
    return subprocess.run(["adb", *args], check=check, capture_output=True, text=True, timeout=180).stdout


def nodes():
    adb("shell", "uiautomator", "dump", "/sdcard/ui.xml", check=False)
    try:
        return list(ET.fromstring(adb("shell", "cat", "/sdcard/ui.xml", check=False)).iter("node"))
    except ET.ParseError:
        return []


def labels(node):
    return (node.get("text", ""), node.get("content-desc", ""))


def find(description, wanted, seconds=60):
    deadline = time.monotonic() + seconds
    seen = []
    while time.monotonic() < deadline:
        seen = nodes()
        for node in seen:
            if wanted(node):
                return node
        time.sleep(1)
    shown = [(label, node.get("resource-id", "")) for node in seen for label in labels(node) if label]
    print(adb("logcat", "-d", "-t", "200", check=False))
    sys.exit(f"never saw {description}; on screen: {shown}")


def tap(node):
    left, top, right, bottom = map(int, re.findall(r"\d+", node.get("bounds")))
    adb("shell", "input", "tap", str((left + right) // 2), str((top + bottom) // 2))


def expect(text):
    node = find(repr(text), lambda node: text in labels(node))
    print(f"ok: {text}")
    return node


def press(text):
    tap(find(repr(text), lambda node: text in labels(node)))


def answer(*buttons):
    def wanted(node):
        return node.get("resource-id", "").split(":id/")[-1] in buttons

    tap(find(f"the system dialog button {buttons}", wanted))


def run(kind, action, expected, *buttons):
    press(kind)
    expect(f"Selected {kind}")
    press(action)
    if buttons:
        answer(*buttons)
    expect(f"{kind}: {expected}")


def main():
    api = int(adb("shell", "getprop", "ro.build.version.sdk").strip())
    apk = next(pathlib.Path(sys.argv[1]).glob("*.apk"))
    adb("install", "-r", str(apk))
    adb("shell", "monkey", "-p", PACKAGE, "-c", "android.intent.category.LAUNCHER", "1")
    find("the demo", lambda node: "nsh-permissions demo" in labels(node), seconds=180)

    run("camera", "Check", "denied")
    run("camera", "Request", "denied", "permission_deny_button")
    run("camera", "Request", "permanentlyDenied", "permission_deny_and_dont_ask_again_button", "permission_deny_button")
    run("camera", "Check", "permanentlyDenied")
    adb("shell", "pm", "grant", PACKAGE, "android.permission.CAMERA")
    run("camera", "Check", "granted")
    run("camera", "Request", "granted")

    run("microphone", "Request", "granted", "permission_allow_foreground_only_button")
    run("locationWhenInUse", "Request", "granted", "permission_allow_foreground_only_button")
    run("contacts", "Request", "granted", "permission_allow_button")

    if api >= 31:
        run("bluetooth", "Check", "denied")
        run("bluetooth", "Request", "granted", "permission_allow_button")
    else:
        run("bluetooth", "Request", "granted")

    if api >= 33:
        run("notifications", "Check", "denied")
        run("notifications", "Request", "granted", "permission_allow_button")
    else:
        run("notifications", "Check", "granted")

    if api >= 34:
        adb("shell", "pm", "grant", PACKAGE, "android.permission.READ_MEDIA_VISUAL_USER_SELECTED")
        run("photos", "Check", "limited")


if __name__ == "__main__":
    main()
