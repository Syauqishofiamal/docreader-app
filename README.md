# DocReader

Open PDF, Word, Excel, PowerPoint, e-books and photos on your Android phone.
Free, no ads, no account, and **no internet access**: what you open stays on your phone.

**[Download the latest version](https://github.com/Syauqishofiamal/docreader-app/releases/latest)**

<p>
  <img src="screenshots/1-home.png" width="200" alt="Start screen with recent files">
  <img src="screenshots/2-word.png" width="200" alt="A Word document">
  <img src="screenshots/3-sheet.png" width="200" alt="An Excel workbook">
  <img src="screenshots/4-slides.png" width="200" alt="A PowerPoint presentation">
  <img src="screenshots/5-pdf.png" width="200" alt="A PDF document">
</p>

## What it opens

| Kind | Files | What you get |
| --- | --- | --- |
| PDF | `.pdf` | Every page, sharp pictures up to 8× zoom, and Find |
| Documents | `.docx` `.odt` `.rtf` | Headings, lists, tables and pictures |
| Spreadsheets | `.xlsx` `.xlsm` `.xlsb` `.xls` `.ods` `.csv` `.tsv` | All sheets, tap a cell to see its full value |
| Presentations | `.pptx` `.ppsx` | Slides with their pictures, speaker notes, full-screen slide show |
| E-books | `.epub` | Chapters and pictures (books without copy protection) |
| Photos | `.jpg` `.png` `.webp` `.gif` | Full screen, pinch or double-tap to zoom, camera details |
| Text | `.txt` `.md` `.json` `.xml` | Markdown shown formatted, JSON tidied up |

Open files with the **Open file** button, or from WhatsApp, Gmail, Files and other
apps with **Open with** or **Share**. Recent files are listed on the start screen.
You can pick between two looks (Steel and Clean), light or dark, and a text size.

DocReader shows files; it does not edit them. Old `.doc` and `.ppt` files,
password-protected files and copy-protected e-books can't be opened: DocReader says so
instead of showing something wrong.

## Install

1. On your phone, open the **[latest release](https://github.com/Syauqishofiamal/docreader-app/releases/latest)**
   and tap **DocReader-…apk** under *Assets* to download it.
2. Open the downloaded file. The first time, Android asks to allow your browser (or
   Files app) to install apps: tap **Settings**, turn on **Allow from this source**,
   and go back.
3. Tap **Install**.

Google Play Protect may say it doesn't recognise the app. That is because DocReader is
not on the Play Store. If you downloaded it from this page, you can tap
**More details → Install anyway**. To be extra sure, see [Check your download](#check-your-download).

**Needs** Android 7.0 or newer on a 64-bit phone (nearly every phone sold since 2017).

## Updates

DocReader can't check for updates itself, because it has no internet access. New
versions appear on the [Releases](https://github.com/Syauqishofiamal/docreader-app/releases)
page: download and install the new APK over the old one and your recent files stay.
To hear about new versions, sign in to GitHub and choose **Watch → Custom → Releases**
at the top of this page.

## Privacy

- Android itself blocks DocReader from going online: the app does not ask for the
  internet permission. Nothing is sent anywhere, and there are no ads, trackers or accounts.
- The recent-files list stays on your phone. Small files opened from other apps (like
  WhatsApp) are kept as a private copy so they open again from the list. Settings →
  **Clear recent files** removes the list and the copies.
- Documents are read by a careful reader built for files from strangers: broken or
  booby-trapped files show a message instead of crashing the app.

## Check your download

Every release lists the SHA-256 of its APK in a `.sha256` file next to it. Every
version of DocReader is signed with the same key, whose certificate SHA-256 is:

```
63:8A:8F:D3:75:2A:ED:1D:0C:97:F3:99:08:BD:6B:3C:95:4A:67:B5:B8:01:E9:7C:46:F0:D8:A8:58:25:FA:44
```

With the Android SDK: `apksigner verify --print-certs DocReader-1.0.0.apk`.
An APK signed with any other key is not from here.

## Problems and ideas

[Open an issue](https://github.com/Syauqishofiamal/docreader-app/issues) and say which
phone and Android version you use. Please don't attach private documents.

## About

DocReader is made by syauqi and is free to download and use. It is built with
open-source software: the list, with each licence, is in the app (Settings →
Open-source licences) and in [THIRD-PARTY-NOTICES.txt](THIRD-PARTY-NOTICES.txt).

DocReader is provided "as is", without warranty of any kind: the maker is not liable
for any loss or damage from using it. Keep your own copies of important documents.

DocReader is not made by or connected with Microsoft, Adobe or Google. Word, Excel and
PowerPoint are trademarks of Microsoft; they are named here only to say which files
DocReader opens.
