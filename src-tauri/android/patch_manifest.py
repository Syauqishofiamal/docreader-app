"""Patches the generated AndroidManifest.xml (run by CI after `tauri android init`).

- Removes the INTERNET permission: DocReader must stay offline.
- Adds "Open with" (VIEW) and "Share" (SEND) for the file types DocReader
  reads, so it shows up in WhatsApp, Files, Gmail and other apps.

Usage: python3 patch_manifest.py path/to/AndroidManifest.xml
"""
import sys
import xml.etree.ElementTree as ET

MIME_TYPES = [
    "application/pdf",
    "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
    "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
    "application/vnd.ms-excel",
    "application/vnd.ms-excel.sheet.macroEnabled.12",
    "application/vnd.ms-excel.sheet.binary.macroEnabled.12",
    "application/vnd.oasis.opendocument.spreadsheet",
    "application/vnd.openxmlformats-officedocument.presentationml.presentation",
    "application/vnd.openxmlformats-officedocument.presentationml.slideshow",
    "application/vnd.oasis.opendocument.text",
    "application/rtf",
    "text/rtf",
    "application/epub+zip",
    "text/csv",
    "text/comma-separated-values",
    "text/tab-separated-values",
    "text/plain",
    "text/markdown",
    "text/x-markdown",
    "application/json",
    "application/xml",
    "text/xml",
    "image/jpeg",
    "image/png",
    "image/webp",
    "image/gif",
]

ANDROID = "http://schemas.android.com/apk/res/android"


def filters():
    types = "\n".join(f'                <data android:mimeType="{t}" />' for t in MIME_TYPES)
    return f"""
            <!-- "Open with": a file another app asks DocReader to show -->
            <intent-filter>
                <action android:name="android.intent.action.VIEW" />
                <category android:name="android.intent.category.DEFAULT" />
                <data android:scheme="content" />
{types}
            </intent-filter>
            <!-- "Share": a file sent to DocReader -->
            <intent-filter>
                <action android:name="android.intent.action.SEND" />
                <category android:name="android.intent.category.DEFAULT" />
{types}
            </intent-filter>
        """


def main(path):
    with open(path, encoding="utf-8") as f:
        text = f.read()

    lines = [ln for ln in text.splitlines(keepends=True) if "android.permission.INTERNET" not in ln]
    text = "".join(lines)

    marker = 'android:name=".MainActivity"'
    start = text.find(marker)
    end = text.find("</activity>", start)
    if start < 0 or end < 0:
        sys.exit("MainActivity not found in the manifest")
    if "android.intent.action.SEND" not in text:
        text = text[:end] + filters() + text[end:]

    # Check the result: valid XML, offline, and the filters on the main activity.
    root = ET.fromstring(text)
    perms = [e.get(f"{{{ANDROID}}}name") for e in root.iter("uses-permission")]
    if "android.permission.INTERNET" in perms:
        sys.exit("INTERNET permission still present")
    activity = next(a for a in root.iter("activity") if a.get(f"{{{ANDROID}}}name") == ".MainActivity")
    actions = {a.get(f"{{{ANDROID}}}name") for a in activity.iter("action")}
    if not {"android.intent.action.VIEW", "android.intent.action.SEND"} <= actions:
        sys.exit("open-with filters missing")

    with open(path, "w", encoding="utf-8") as f:
        f.write(text)
    print(f"patched {path}: offline, opens {len(MIME_TYPES)} file types")


if __name__ == "__main__":
    main(sys.argv[1])
