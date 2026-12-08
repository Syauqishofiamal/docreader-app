#!/usr/bin/env python3
"""Generates the doc-core test fixtures in crates/doc-core/tests/fixtures.

Everything is built by hand with the standard library so the bytes are
deterministic and reviewable. The only optional extra is `xlwt` for the
legacy .xls fixtures:  python3 -m pip install xlwt==1.3.0

Usage:  python3 scripts/gen_fixtures.py            (all fixtures)
        python3 scripts/gen_fixtures.py deck.pptx  (only the ones named)
"""

import io
import os
import random
import struct
import sys
import zipfile
import zlib

OUT = os.path.join(os.path.dirname(__file__), "..", "crates", "doc-core", "tests", "fixtures")
FIXED_TIME = (2026, 11, 1, 12, 0, 0)


ONLY = set(sys.argv[1:])


def write(name, data):
    if ONLY and name not in ONLY:
        return
    path = os.path.join(OUT, name)
    with open(path, "wb") as f:
        f.write(data)
    print(f"  {name:28} {len(data):>10,} bytes")


def make_zip(entries, method=zipfile.ZIP_DEFLATED):
    buf = io.BytesIO()
    with zipfile.ZipFile(buf, "w", method) as z:
        for name, data in entries:
            info = zipfile.ZipInfo(name, date_time=FIXED_TIME)
            info.compress_type = method
            z.writestr(info, data if isinstance(data, bytes) else data.encode("utf-8"))
    return buf.getvalue()


CORE = """<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<cp:coreProperties xmlns:cp="http://schemas.openxmlformats.org/package/2006/metadata/core-properties" xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:dcterms="http://purl.org/dc/terms/" xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance">
<dc:title>{title}</dc:title><dc:creator>A. Rahman</dc:creator><cp:lastModifiedBy>S. Tan</cp:lastModifiedBy>
<dcterms:created xsi:type="dcterms:W3CDTF">2026-01-04T09:12:00Z</dcterms:created>
<dcterms:modified xsi:type="dcterms:W3CDTF">2026-10-30T16:45:00Z</dcterms:modified>
</cp:coreProperties>"""
APP = """<?xml version="1.0" encoding="UTF-8"?><Properties xmlns="http://schemas.openxmlformats.org/officeDocument/2006/extended-properties"><Application>Microsoft Excel</Application></Properties>"""


# ---------------------------------------------------------------- xlsx
def xlsx(macro=False):
    sheets = [("Orders", False), ("Summary", False), ("Old prices", True)]
    ct_extra = '<Default Extension="bin" ContentType="application/vnd.ms-office.vbaProject"/>' if macro else ""
    main_ct = "application/vnd.ms-excel.sheet.macroEnabled.main+xml" if macro else \
        "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"
    content_types = f"""<?xml version="1.0" encoding="UTF-8"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
<Default Extension="xml" ContentType="application/xml"/>{ct_extra}
<Override PartName="/xl/workbook.xml" ContentType="{main_ct}"/>
{''.join(f'<Override PartName="/xl/worksheets/sheet{i+1}.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/>' for i in range(len(sheets)))}
<Override PartName="/xl/sharedStrings.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sharedStrings+xml"/>
<Override PartName="/xl/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml"/>
</Types>"""
    rels = """<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/>
<Relationship Id="rId2" Type="http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties" Target="docProps/core.xml"/>
<Relationship Id="rId3" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/extended-properties" Target="docProps/app.xml"/>
</Relationships>"""
    wb = """<?xml version="1.0" encoding="UTF-8"?>
<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets>""" + "".join(
        '<sheet name="%s" sheetId="%d"%s r:id="rId%d"/>' % (n, i + 1, ' state="hidden"' if h else "", i + 1)
        for i, (n, h) in enumerate(sheets)
    ) + "</sheets></workbook>"
    wb_rels = """<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">""" + "".join(
        f'<Relationship Id="rId{i+1}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet{i+1}.xml"/>'
        for i in range(len(sheets))
    ) + f'<Relationship Id="rId{len(sheets)+1}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/sharedStrings" Target="sharedStrings.xml"/>' \
        + f'<Relationship Id="rId{len(sheets)+2}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/></Relationships>'
    strings = ["Order", "Date", "Region", "Total", "SO-10401", "East", "SO-10402", "South & <Co>",
               "Region", "Revenue", "Product", "2025 price", "Desk lamp"]
    sst = '<?xml version="1.0" encoding="UTF-8"?><sst xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" count="%d" uniqueCount="%d">' % (len(strings), len(strings)) \
        + "".join(f"<si><t>{s.replace('&', '&amp;').replace('<', '&lt;').replace('>', '&gt;')}</t></si>" for s in strings) + "</sst>"
    # style 1 = date (numFmtId 14)
    styles = """<?xml version="1.0" encoding="UTF-8"?><styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
<fonts count="1"><font><sz val="11"/><name val="Calibri"/></font></fonts><fills count="1"><fill><patternFill patternType="none"/></fill></fills>
<borders count="1"><border/></borders><cellStyleXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/></cellStyleXfs>
<cellXfs count="2"><xf numFmtId="0" fontId="0" fillId="0" borderId="0" xfId="0"/><xf numFmtId="14" fontId="0" fillId="0" borderId="0" xfId="0" applyNumberFormat="1"/></cellXfs></styleSheet>"""

    def sheet(rows):
        out = ['<?xml version="1.0" encoding="UTF-8"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData>']
        for r, cells in enumerate(rows, start=1):
            out.append(f'<row r="{r}">')
            for c, cell in enumerate(cells):
                ref = f"{chr(65 + c)}{r}"
                kind, val = cell
                if kind == "s":
                    out.append(f'<c r="{ref}" t="s"><v>{val}</v></c>')
                elif kind == "d":
                    out.append(f'<c r="{ref}" s="1"><v>{val}</v></c>')
                else:
                    out.append(f'<c r="{ref}"><v>{val}</v></c>')
            out.append("</row>")
        out.append("</sheetData></worksheet>")
        return "".join(out)

    orders = sheet([
        [("s", 0), ("s", 1), ("s", 2), ("s", 3)],
        [("s", 4), ("d", 46030), ("s", 5), ("n", 112.5)],
        [("s", 6), ("d", 46185), ("s", 7), ("n", 0.30000000000000004)],
    ])
    summary = sheet([[("s", 8), ("s", 9)], [("s", 5), ("n", 9119)]])
    old = sheet([[("s", 10), ("s", 11)], [("s", 12), ("n", 21)]])
    entries = [
        ("[Content_Types].xml", content_types), ("_rels/.rels", rels),
        ("docProps/core.xml", CORE.format(title="Sales 2026")), ("docProps/app.xml", APP),
        ("xl/workbook.xml", wb), ("xl/_rels/workbook.xml.rels", wb_rels),
        ("xl/sharedStrings.xml", sst), ("xl/styles.xml", styles),
        ("xl/worksheets/sheet1.xml", orders), ("xl/worksheets/sheet2.xml", summary), ("xl/worksheets/sheet3.xml", old),
    ]
    if macro:
        # Stand-in VBA project: never read or run by DocReader.
        entries.append(("xl/vbaProject.bin", b"\xD0\xCF\x11\xE0 not a real macro project"))
    return make_zip(entries)


# ---------------------------------------------------------------- docx
W = 'xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"'


def docx(body_xml=None, extra=None, numbering=None):
    if body_xml is None:
        def p(text, style=None, num=None, runs=None):
            ppr = ""
            if style or num:
                ppr = "<w:pPr>" + (f'<w:pStyle w:val="{style}"/>' if style else "") + \
                      (f'<w:numPr><w:ilvl w:val="0"/><w:numId w:val="{num}"/></w:numPr>' if num else "") + "</w:pPr>"
            rs = runs or [(text, "")]
            return f"<w:p>{ppr}" + "".join(
                f'<w:r>{f"<w:rPr>{fmt}</w:rPr>" if fmt else ""}<w:t xml:space="preserve">{t}</w:t></w:r>' for t, fmt in rs) + "</w:p>"
        cell = lambda t: f"<w:tc><w:p><w:r><w:t>{t}</w:t></w:r></w:p></w:tc>"
        body_xml = "".join([
            p("Quarterly Operations Review", style="Title"),
            p(None, runs=[("Revenue finished ", ""), ("0.8% above target", "<w:b/>"), (", mostly in the ", ""), ("East", "<w:i/>"), (" region.", "")]),
            p("Summary", style="Heading1"),
            p("Delivery time fell", num=1), p("Returns held at 2.1%", num=1),
            p("Review pricing", num=2), p("Roll out scanning", num=2),
            '<w:tbl><w:tr>' + cell("Region") + cell("Revenue") + '</w:tr><w:tr>' + cell("North") + cell("8,412") + '</w:tr></w:tbl>',
            '<w:p><w:r><w:t xml:space="preserve">Delivery improved </w:t></w:r><w:ins w:id="1" w:author="S. Tan"><w:r><w:t>for the second quarter</w:t></w:r></w:ins>'
            '<w:del w:id="2" w:author="S. Tan"><w:r><w:delText>slightly</w:delText></w:r></w:del><w:r><w:t>.</w:t></w:r></w:p>',
            '<w:p><w:r><w:t>Tom &amp; Jerry &lt;script&gt;alert(1)&lt;/script&gt; &#169;</w:t></w:r></w:p>',
        ])
    document = f'<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:document {W}><w:body>{body_xml}</w:body></w:document>'
    numbering = numbering or f"""<?xml version="1.0" encoding="UTF-8"?><w:numbering {W}>
<w:abstractNum w:abstractNumId="10"><w:lvl w:ilvl="0"><w:numFmt w:val="bullet"/></w:lvl></w:abstractNum>
<w:abstractNum w:abstractNumId="20"><w:lvl w:ilvl="0"><w:numFmt w:val="decimal"/></w:lvl></w:abstractNum>
<w:num w:numId="1"><w:abstractNumId w:val="10"/></w:num><w:num w:numId="2"><w:abstractNumId w:val="20"/></w:num></w:numbering>"""
    comments = f"""<?xml version="1.0" encoding="UTF-8"?><w:comments {W}>
<w:comment w:id="0" w:author="S. Tan"><w:p><w:r><w:t>Add last year's numbers?</w:t></w:r></w:p></w:comment></w:comments>"""
    ct = """<?xml version="1.0" encoding="UTF-8"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/>
<Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/></Types>"""
    rels = """<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>"""
    entries = [("[Content_Types].xml", ct), ("_rels/.rels", rels), ("word/document.xml", document),
               ("word/numbering.xml", numbering), ("word/comments.xml", comments),
               ("docProps/core.xml", CORE.format(title="Quarterly Operations Review"))]
    return make_zip(entries + (extra or []))


# ---------------------------------------------------------------- docx table laid out like Word
def docx_table():
    """A table like a university teaching plan: a header cell merged down two
    rows, one across two columns, shading, centred automatic week numbers that
    follow on from a numbered paragraph, a restarted list and column widths."""
    num = lambda n, jc="": f'<w:pPr><w:numPr><w:ilvl w:val="0"/><w:numId w:val="{n}"/></w:numPr>{jc}</w:pPr>'
    centre = '<w:jc w:val="center"/>'
    tc = lambda text="", ppr="", tcpr="": (f"<w:tc>{f'<w:tcPr>{tcpr}</w:tcPr>' if tcpr else ''}<w:p>{ppr}"
                                           + (f"<w:r><w:t>{text}</w:t></w:r>" if text else "") + "</w:p></w:tc>")
    week = lambda n, a, b: "<w:tr>" + tc(ppr=num(n, centre)) + tc(a) + tc(b) + "</w:tr>"
    body = (f"<w:p>{num(3)}<w:r><w:t>Before the table</w:t></w:r></w:p>"
            '<w:tbl><w:tblPr><w:tblStyle w:val="TableGrid"/></w:tblPr><w:tblGrid>'
            '<w:gridCol w:w="1000"/><w:gridCol w:w="3000"/><w:gridCol w:w="6000"/>'
            '<w:tblGridChange w:id="9"><w:tblGrid><w:gridCol w:w="5"/></w:tblGrid></w:tblGridChange></w:tblGrid>'
            "<w:tr>" + tc("WEEK", f"<w:pPr>{centre}</w:pPr>",
                          '<w:vMerge w:val="restart"/><w:vAlign w:val="center"/><w:shd w:val="clear" w:color="auto" w:fill="1F3864"/>')
            + tc("NOTES", tcpr='<w:gridSpan w:val="2"/>') + "</w:tr>"
            "<w:tr>" + tc(tcpr="<w:vMerge/>") + tc("Holidays", num(4)) + tc("Other") + "</w:tr>"
            + week(3, "Topic 1", "") + week(3, "Topic 2", "Test (20%)") + week(5, "Revision", "")
            + "</w:tbl>")
    numbering = f"""<?xml version="1.0" encoding="UTF-8"?><w:numbering {W}>
<w:abstractNum w:abstractNumId="30"><w:lvl w:ilvl="0"><w:start w:val="1"/><w:numFmt w:val="decimal"/><w:lvlText w:val="%1."/></w:lvl></w:abstractNum>
<w:abstractNum w:abstractNumId="31"><w:lvl w:ilvl="0"><w:start w:val="1"/><w:numFmt w:val="lowerRoman"/><w:lvlText w:val="%1."/></w:lvl></w:abstractNum>
<w:num w:numId="3"><w:abstractNumId w:val="30"/></w:num><w:num w:numId="4"><w:abstractNumId w:val="31"/></w:num>
<w:num w:numId="5"><w:abstractNumId w:val="30"/><w:lvlOverride w:ilvl="0"><w:startOverride w:val="7"/></w:lvlOverride></w:num></w:numbering>"""
    return docx(body, numbering=numbering)


# ---------------------------------------------------------------- ods
def ods(content=None):
    if content is None:
        content = """<?xml version="1.0" encoding="UTF-8"?>
<office:document-content xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" office:version="1.2">
<office:body><office:spreadsheet>
<table:table table:name="Budget">
<table:table-row><table:table-cell office:value-type="string"><text:p>Category</text:p></table:table-cell><table:table-cell office:value-type="string"><text:p>Planned</text:p></table:table-cell><table:table-cell table:number-columns-repeated="1020"/></table:table-row>
<table:table-row><table:table-cell office:value-type="string"><text:p>Rent</text:p></table:table-cell><table:table-cell office:value-type="float" office:value="1200"><text:p>1200</text:p></table:table-cell><table:table-cell table:number-columns-repeated="1020"/></table:table-row>
<table:table-row table:number-rows-repeated="1048570"><table:table-cell table:number-columns-repeated="1022"/></table:table-row>
</table:table>
</office:spreadsheet></office:body></office:document-content>"""
    entries = [("mimetype", "application/vnd.oasis.opendocument.spreadsheet"),
               ("META-INF/manifest.xml", '<?xml version="1.0"?><manifest:manifest xmlns:manifest="urn:oasis:names:tc:opendocument:xmlns:manifest:1.0"/>'),
               ("content.xml", content)]
    buf = io.BytesIO()
    with zipfile.ZipFile(buf, "w") as z:
        for i, (name, data) in enumerate(entries):
            info = zipfile.ZipInfo(name, date_time=FIXED_TIME)
            info.compress_type = zipfile.ZIP_STORED if i == 0 else zipfile.ZIP_DEFLATED
            z.writestr(info, data.encode())
    return buf.getvalue()


def ods_bomb():
    content = """<?xml version="1.0" encoding="UTF-8"?>
<office:document-content xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0">
<office:body><office:spreadsheet><table:table table:name="Bomb">
<table:table-row table:number-rows-repeated="1000000"><table:table-cell office:value-type="float" office:value="1" table:number-columns-repeated="16384"><text:p>1</text:p></table:table-cell></table:table-row>
</table:table></office:spreadsheet></office:body></office:document-content>"""
    return ods(content)


# ---------------------------------------------------------------- xlsb
def brt(typ, data=b""):
    t = bytes([typ]) if typ < 0x80 else bytes([(typ & 0x7F) | 0x80, (typ >> 7) & 0x7F])
    n, ln = len(data), b""
    while True:
        b = n & 0x7F
        n >>= 7
        ln += bytes([b | (0x80 if n else 0)])
        if not n:
            break
    return t + ln + data


def wide(s):
    return struct.pack("<I", len(s)) + s.encode("utf-16-le")


def xlsb(rel_ok=True, huge_record=False):
    wb = brt(0x0083) + brt(0x0099, b"\x00" * 12) + brt(0x008F) + \
        brt(0x009C, struct.pack("<II", 0, 1) + wide("rId1" if rel_ok else "rId9") + wide("Data")) + \
        brt(0x0090) + brt(0x0084)
    cell_st = lambda col, s: brt(0x0006, struct.pack("<II", col, 0) + wide(s))
    cell_num = lambda col, v: brt(0x0005, struct.pack("<II", col, 0) + struct.pack("<d", v))
    row = lambda r: brt(0x0000, struct.pack("<I", r) + b"\x00" * 13)
    sheet = brt(0x0081) + brt(0x0094, struct.pack("<IIII", 0, 1, 0, 1)) + brt(0x0091) + \
        row(0) + cell_st(0, "Item") + cell_st(1, "Price") + \
        row(1) + cell_st(0, "Stapler") + cell_num(1, 7.25) + brt(0x0092) + brt(0x0082)
    if huge_record:
        # A record that claims ~256 MB but has 3 bytes behind it.
        sheet = brt(0x0081) + b"\x94\x01" + b"\xFF\xFF\xFF\x7F" + b"abc"
    rels = """<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.bin"/></Relationships>"""
    ct = """<?xml version="1.0" encoding="UTF-8"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
<Default Extension="bin" ContentType="application/vnd.ms-excel.sheet.binary.macroEnabled.main"/><Default Extension="xml" ContentType="application/xml"/></Types>"""
    return make_zip([("[Content_Types].xml", ct), ("xl/workbook.bin", wb),
                     ("xl/_rels/workbook.bin.rels", rels), ("xl/worksheets/sheet1.bin", sheet)])


# ---------------------------------------------------------------- pdf
def pdf():
    objs = [
        b"<< /Type /Catalog /Pages 2 0 R >>",
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>",
        None,
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
    ]
    stream = b"BT /F1 24 Tf 72 760 Td (Desk lamp user guide) Tj ET"
    objs[3] = b"<< /Length %d >>\nstream\n" % len(stream) + stream + b"\nendstream"
    out = bytearray(b"%PDF-1.4\n%\xe2\xe3\xcf\xd3\n")
    offsets = []
    for i, o in enumerate(objs, start=1):
        offsets.append(len(out))
        out += b"%d 0 obj\n" % i + o + b"\nendobj\n"
    xref = len(out)
    out += b"xref\n0 %d\n0000000000 65535 f \n" % (len(objs) + 1)
    for off in offsets:
        out += b"%010d 00000 n \n" % off
    out += b"trailer\n<< /Size %d /Root 1 0 R >>\nstartxref\n%d\n%%%%EOF\n" % (len(objs) + 1, xref)
    return bytes(out)


# ---------------------------------------------------------------- hostile
def zip_bomb():
    # 400 MB of zeros in one entry: declared size and ratio both over the limits.
    comp = zlib.compressobj(9, zlib.DEFLATED, -15)
    chunk = b"\x00" * (1 << 20)
    data = b"".join(comp.compress(chunk) for _ in range(400)) + comp.flush()
    size, crc = 400 << 20, 0
    for _ in range(400):
        crc = zlib.crc32(chunk, crc)
    return raw_zip("xl/worksheets/sheet1.xml", data, size, size, crc)


def lying_zip():
    # 60 MB of zeros whose headers claim only 1,000 bytes.
    comp = zlib.compressobj(9, zlib.DEFLATED, -15)
    chunk = b"\x00" * (1 << 20)
    data = b"".join(comp.compress(chunk) for _ in range(60)) + comp.flush()
    return raw_zip("word/document.xml", data, 1000, 60 << 20, 0)


def raw_zip(name, data, declared, _real, crc):
    name_b = name.encode()
    local = struct.pack("<IHHHHHIIIHH", 0x04034B50, 20, 0, 8, 0, 0x21, crc, len(data), declared, len(name_b), 0) + name_b
    central = struct.pack("<IHHHHHHIIIHHHHHII", 0x02014B50, 20, 20, 0, 8, 0, 0x21, crc, len(data), declared,
                          len(name_b), 0, 0, 0, 0, 0, 0) + name_b
    end = struct.pack("<IHHHHIIH", 0x06054B50, 0, 0, 1, 1, len(central), len(local) + len(data), 0)
    return local + data + central + end


def deep_docx():
    depth = 5000
    return docx("<w:p>" * depth + "</w:p>" * depth)


def xxe_docx():
    document = ('<?xml version="1.0"?><!DOCTYPE d [<!ENTITY x SYSTEM "http://example.invalid/steal">]>'
                f'<w:document {W}><w:body><w:p><w:r><w:t>&x;</w:t></w:r></w:p></w:body></w:document>')
    buf = io.BytesIO()
    with zipfile.ZipFile(buf, "w") as z:
        for name, data in [("[Content_Types].xml", "<Types/>"), ("word/document.xml", document)]:
            info = zipfile.ZipInfo(name, date_time=FIXED_TIME)
            z.writestr(info, data)
    return buf.getvalue()


def xls_files():
    try:
        import xlwt  # noqa: F401
    except ImportError:
        print("  (skipping .xls fixtures: pip install xlwt==1.3.0)")
        return
    import xlwt
    wb = xlwt.Workbook()
    s = wb.add_sheet("Inventory")
    for c, v in enumerate(["Item", "Qty", "Price"]):
        s.write(0, c, v)
    s.write(1, 0, "Stapler")
    s.write(1, 1, 12)
    s.write(1, 2, 7.25)
    h = wb.add_sheet("Hidden notes")
    h.write(0, 0, "secret plan")
    h.visibility = 1
    buf = io.BytesIO()
    wb.save(buf)
    write("legacy.xls", buf.getvalue())

    bomb = xlwt.Workbook()
    b = bomb.add_sheet("Sparse")
    b.write(0, 0, "top left")
    b.write(65535, 255, "bottom right")
    buf = io.BytesIO()
    bomb.save(buf)
    write("hostile_sparse.xls", buf.getvalue())

# ---------------------------------------------------------------- pictures
def png(w=4, h=3, rgb=(0x36, 0xd6, 0x7e)):
    """A tiny valid PNG of one colour."""
    def chunk(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data) & 0xFFFFFFFF)
    raw = b"".join(b"\x00" + bytes(rgb) * w for _ in range(h))
    return (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 2, 0, 0, 0))
            + chunk(b"IDAT", zlib.compress(raw)) + chunk(b"IEND", b""))


def png_header_only(w, h):
    """A PNG that claims a huge size (only the header is real)."""
    ihdr = struct.pack(">IIBBBBB", w, h, 8, 2, 0, 0, 0)
    return b"\x89PNG\r\n\x1a\n" + struct.pack(">I", 13) + b"IHDR" + ihdr + struct.pack(">I", zlib.crc32(b"IHDR" + ihdr) & 0xFFFFFFFF)


# ---------------------------------------------------------------- docx with pictures
def docx_pictures():
    drawing = lambda rid, descr: (
        '<w:r><w:drawing><wp:inline xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing">'
        '<wp:extent cx="2540000" cy="1905000"/>'
        f'<wp:docPr id="1" name="Picture 1" descr="{descr}"/>'
        '<a:graphic xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/picture">'
        '<pic:pic xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture"><pic:blipFill>'
        f'<a:blip xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" r:embed="{rid}"/>'
        '</pic:blipFill></pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing></w:r>')
    body = ("<w:p><w:r><w:t>Before the picture.</w:t></w:r>" + drawing("rIdImg", "Sales by region") + "</w:p>"
            "<w:p>" + drawing("rIdWeb", "From the web") + "</w:p>"
            "<w:tbl><w:tr><w:tc><w:p><w:r><w:t>Cell</w:t></w:r>" + drawing("rIdImg", "In a cell") + "</w:p></w:tc></w:tr></w:tbl>"
            "<w:p><w:r><w:t>After.</w:t></w:r></w:p>")
    rels = """<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rIdImg" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="media/image1.png"/>
<Relationship Id="rIdWeb" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="http://example.invalid/track.png" TargetMode="External"/>
</Relationships>"""
    return docx(body, extra=[("word/_rels/document.xml.rels", rels), ("word/media/image1.png", png()),
                             ("word/media/notes.txt", "not a picture")])


# ---------------------------------------------------------------- pptx
P_NS = ('xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" '
        'xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" '
        'xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main"')
REL_NS = 'xmlns="http://schemas.openxmlformats.org/package/2006/relationships"'
RT = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/"


def rels_xml(items):
    external = ' TargetMode="External"'
    body = "".join(
        f'<Relationship Id="{i}" Type="{RT}{t}" Target="{target}"{external if ext else ""}/>'
        for i, t, target, ext in items)
    return f'<?xml version="1.0" encoding="UTF-8"?><Relationships {REL_NS}>{body}</Relationships>'


def sp(name, text_xml, ph=None, xfrm=None, extra_sppr="", style="", body_pr="<a:bodyPr/>", lst=""):
    nv = f'<p:nvPr><p:ph type="{ph[0]}"{f" idx={chr(34)}{ph[1]}{chr(34)}" if ph[1] else ""}/></p:nvPr>' if ph else "<p:nvPr/>"
    x = f'<a:xfrm><a:off x="{xfrm[0]}" y="{xfrm[1]}"/><a:ext cx="{xfrm[2]}" cy="{xfrm[3]}"/></a:xfrm>' if xfrm else ""
    return (f'<p:sp><p:nvSpPr><p:cNvPr id="2" name="{name}"/><p:cNvSpPr/>{nv}</p:nvSpPr><p:spPr>{x}{extra_sppr}</p:spPr>{style}'
            f'<p:txBody>{body_pr}<a:lstStyle>{lst}</a:lstStyle>{text_xml}</p:txBody></p:sp>')


def para(text, lvl=0, rpr="", ppr=""):
    lv = f' lvl="{lvl}"' if lvl else ""
    return f'<a:p><a:pPr{lv}{ppr}/><a:r><a:rPr lang="en-US"{rpr}/><a:t>{text}</a:t></a:r></a:p>'


def slide_xml(shapes, attrs="", bg="", clr_ovr=""):
    return (f'<?xml version="1.0" encoding="UTF-8" standalone="yes"?><p:sld {P_NS}{attrs}><p:cSld>{bg}<p:spTree>'
            '<p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/>'
            f'{shapes}</p:spTree></p:cSld>{clr_ovr}</p:sld>')


def pptx():
    W16, H9 = 12192000, 6858000
    theme = f"""<?xml version="1.0" encoding="UTF-8"?><a:theme {P_NS} name="Fixture"><a:themeElements><a:clrScheme name="Fixture">
<a:dk1><a:sysClr val="windowText" lastClr="000000"/></a:dk1><a:lt1><a:sysClr val="window" lastClr="FFFFFF"/></a:lt1>
<a:dk2><a:srgbClr val="1F2A44"/></a:dk2><a:lt2><a:srgbClr val="EEECE1"/></a:lt2>
<a:accent1><a:srgbClr val="C0504D"/></a:accent1><a:accent2><a:srgbClr val="4F81BD"/></a:accent2>
<a:accent3><a:srgbClr val="9BBB59"/></a:accent3><a:accent4><a:srgbClr val="8064A2"/></a:accent4>
<a:accent5><a:srgbClr val="4BACC6"/></a:accent5><a:accent6><a:srgbClr val="F79646"/></a:accent6>
<a:hlink><a:srgbClr val="0000FF"/></a:hlink><a:folHlink><a:srgbClr val="800080"/></a:folHlink>
</a:clrScheme></a:themeElements></a:theme>"""
    logo = (f'<p:pic><p:nvPicPr><p:cNvPr id="9" name="Logo" descr="Company logo"/><p:cNvPicPr/><p:nvPr/></p:nvPicPr>'
            '<p:blipFill><a:blip r:embed="rIdLogo"/></p:blipFill>'
            '<p:spPr><a:xfrm><a:off x="11000000" y="200000"/><a:ext cx="900000" cy="600000"/></a:xfrm></p:spPr></p:pic>')
    master = (f'<?xml version="1.0" encoding="UTF-8"?><p:sldMaster {P_NS}><p:cSld><p:bg><p:bgRef idx="1001"><a:schemeClr val="bg1"/></p:bgRef></p:bg><p:spTree>'
              '<p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/>'
              + sp("Title", "<a:p><a:r><a:t>Master title</a:t></a:r></a:p>", ph=("title", None), xfrm=(838200, 365125, 10515600, 1325563),
                   body_pr='<a:bodyPr anchor="ctr"/>')
              + sp("Body", "<a:p><a:r><a:t>Master text</a:t></a:r></a:p>", ph=("body", "1"), xfrm=(838200, 1825625, 10515600, 4351338))
              + logo +
              '</p:spTree></p:cSld><p:clrMap bg1="lt1" tx1="dk1" bg2="lt2" tx2="dk2" accent1="accent1" accent2="accent2" accent3="accent3" '
              'accent4="accent4" accent5="accent5" accent6="accent6" hlink="hlink" folHlink="folHlink"/>'
              '<p:sldLayoutIdLst><p:sldLayoutId id="2147483649" r:id="rId1"/></p:sldLayoutIdLst><p:txStyles>'
              '<p:titleStyle><a:lvl1pPr algn="l"><a:defRPr sz="4400"><a:solidFill><a:schemeClr val="tx1"/></a:solidFill></a:defRPr></a:lvl1pPr></p:titleStyle>'
              '<p:bodyStyle><a:lvl1pPr><a:buChar char="•"/><a:defRPr sz="2800"/></a:lvl1pPr><a:lvl2pPr><a:buChar char="–"/><a:defRPr sz="2400"/></a:lvl2pPr></p:bodyStyle>'
              '<p:otherStyle><a:lvl1pPr><a:defRPr sz="1800"/></a:lvl1pPr></p:otherStyle></p:txStyles></p:sldMaster>')
    layout_title = (f'<?xml version="1.0" encoding="UTF-8"?><p:sldLayout {P_NS} type="title"><p:cSld><p:spTree>'
                    '<p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/>'
                    + sp("Title", "<a:p/>", ph=("ctrTitle", None), xfrm=(1524000, 1122363, 9144000, 2387600), body_pr='<a:bodyPr anchor="b"/>',
                         lst='<a:lvl1pPr algn="ctr"><a:defRPr sz="6000"/></a:lvl1pPr>')
                    + sp("Subtitle", "<a:p/>", ph=("subTitle", "1"), xfrm=(1524000, 3602038, 9144000, 1655762),
                         lst='<a:lvl1pPr algn="ctr"><a:buNone/><a:defRPr sz="2400"/></a:lvl1pPr>')
                    + '</p:spTree></p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:sldLayout>')
    layout_content = (f'<?xml version="1.0" encoding="UTF-8"?><p:sldLayout {P_NS} type="obj"><p:cSld><p:spTree>'
                      '<p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/>'
                      + sp("Title", "<a:p/>", ph=("title", None)) + sp("Content", "<a:p/>", ph=("body", "1"))
                      + '</p:spTree></p:cSld></p:sldLayout>')
    layout_rels = rels_xml([("rId1", "slideMaster", "../slideMasters/slideMaster1.xml", False)])
    s1 = slide_xml(sp("Title 1", para("Quarterly Review"), ph=("ctrTitle", None))
                   + sp("Subtitle 2", para("Operations &amp; logistics · Q3 2026"), ph=("subTitle", "1")))
    table = ('<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id="5" name="Table"/><p:cNvGraphicFramePr/><p:nvPr/></p:nvGraphicFramePr>'
             '<p:xfrm><a:off x="6400000" y="4200000"/><a:ext cx="5000000" cy="1500000"/></p:xfrm><a:graphic>'
             '<a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/table"><a:tbl>'
             '<a:tr h="370840"><a:tc><a:txBody><a:bodyPr/><a:p><a:r><a:t>Region</a:t></a:r></a:p></a:txBody></a:tc>'
             '<a:tc><a:txBody><a:bodyPr/><a:p><a:r><a:t>Revenue</a:t></a:r></a:p></a:txBody></a:tc></a:tr>'
             '<a:tr h="370840"><a:tc><a:txBody><a:bodyPr/><a:p><a:r><a:t>East</a:t></a:r></a:p></a:txBody></a:tc>'
             '<a:tc><a:txBody><a:bodyPr/><a:p><a:r><a:t>9,119</a:t></a:r></a:p></a:txBody></a:tc></a:tr>'
             '</a:tbl></a:graphicData></a:graphic></p:graphicFrame>')
    chart = ('<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id="6" name="Chart"/><p:cNvGraphicFramePr/><p:nvPr/></p:nvGraphicFramePr>'
             '<p:xfrm><a:off x="6400000" y="1800000"/><a:ext cx="5000000" cy="2200000"/></p:xfrm><a:graphic>'
             '<a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/chart"><c:chart xmlns:c="http://schemas.openxmlformats.org/drawingml/2006/chart" r:id="rIdChart"/>'
             '</a:graphicData></a:graphic></p:graphicFrame>')
    pic = lambda rid, name, x: (f'<p:pic><p:nvPicPr><p:cNvPr id="7" name="{name}" descr="{name}"/><p:cNvPicPr/><p:nvPr/></p:nvPicPr>'
                                f'<p:blipFill><a:blip r:embed="{rid}"/><a:srcRect l="10000" r="10000"/></p:blipFill>'
                                f'<p:spPr><a:xfrm><a:off x="{x}" y="1800000"/><a:ext cx="2000000" cy="1500000"/></a:xfrm></p:spPr></p:pic>')
    s2 = slide_xml(
        sp("Title 1", para("Results"), ph=("title", None))
        + sp("Content 2", para("Revenue up ", rpr=' b="1"').replace("</a:p>", "<a:r><a:rPr/><a:t>0.8%</a:t></a:r></a:p>")
             + para("East led the regions", lvl=1)
             + '<a:p><a:pPr><a:buNone/></a:pPr><a:r><a:rPr sz="1400" i="1"><a:solidFill><a:srgbClr val="C00000"/></a:solidFill></a:rPr><a:t>Source: finance</a:t></a:r></a:p>'
             '<a:p><a:pPr><a:buAutoNum type="arabicPeriod"/></a:pPr><a:r><a:t>Step one</a:t></a:r></a:p>',
             ph=("body", "1"))
        + pic("rIdPic", "Sales chart", 300000) + pic("rIdWeb", "Tracking pixel", 2600000) + pic("rIdEscape", "Escape", 4900000)
        + table + chart)
    group = ('<p:grpSp><p:nvGrpSpPr><p:cNvPr id="10" name="Group"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr>'
             '<p:grpSpPr><a:xfrm><a:off x="6096000" y="0"/><a:ext cx="6096000" cy="3429000"/><a:chOff x="0" y="0"/><a:chExt cx="12192000" cy="6858000"/></a:xfrm></p:grpSpPr>'
             + sp("Grouped", para("In a group"), xfrm=(0, 0, 12192000, 6858000)) + '</p:grpSp>')
    ellipse = sp("Badge", para("New"), xfrm=(800000, 3000000, 2000000, 2000000), extra_sppr='<a:prstGeom prst="ellipse"><a:avLst/></a:prstGeom>',
                 style='<p:style><a:lnRef idx="0"><a:schemeClr val="accent1"/></a:lnRef><a:fillRef idx="1"><a:schemeClr val="accent1"/></a:fillRef>'
                       '<a:effectRef idx="0"><a:schemeClr val="accent1"/></a:effectRef><a:fontRef idx="minor"><a:schemeClr val="lt1"/></a:fontRef></p:style>')
    s3 = slide_xml(sp("Title 1", para("Backup slide"), ph=("title", None)) + ellipse + group,
                   attrs=' show="0"', bg='<p:bg><p:bgPr><a:solidFill><a:schemeClr val="bg2"/></a:solidFill><a:effectLst/></p:bgPr></p:bg>',
                   clr_ovr='<p:clrMapOvr><a:overrideClrMapping bg1="dk1" tx1="lt1" bg2="dk2" tx2="lt2" accent1="accent1" accent2="accent2" accent3="accent3" '
                           'accent4="accent4" accent5="accent5" accent6="accent6" hlink="hlink" folHlink="folHlink"/></p:clrMapOvr>')
    alt = ('<mc:AlternateContent xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006"><mc:Choice Requires="p14">'
           + sp("New", para("Choice text"), xfrm=(0, 0, 100, 100)) + '</mc:Choice><mc:Fallback>'
           + sp("Old", para("Fallback text"), xfrm=(500000, 4000000, 6000000, 800000)) + '</mc:Fallback></mc:AlternateContent>')
    s4 = slide_xml(sp("Text 1", para("Tom &amp; Jerry &lt;script&gt;alert(1)&lt;/script&gt;", rpr=' sz="4000"'),
                      xfrm=(500000, 500000, 11000000, 1500000), body_pr='<a:bodyPr><a:normAutofit fontScale="50000"/></a:bodyPr>') + alt,
                   attrs=' showMasterSp="0"')
    notes = (f'<?xml version="1.0" encoding="UTF-8"?><p:notes {P_NS}><p:cSld><p:spTree><p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/>'
             + sp("Notes", para("Welcome everyone, thank the team."), ph=("body", "1")) + '</p:spTree></p:cSld></p:notes>')
    pres = (f'<?xml version="1.0" encoding="UTF-8"?><p:presentation {P_NS}><p:sldMasterIdLst><p:sldMasterId id="2147483648" r:id="rIdM"/></p:sldMasterIdLst>'
            '<p:sldIdLst><p:sldId id="256" r:id="rId2"/><p:sldId id="257" r:id="rId3"/><p:sldId id="258" r:id="rId4"/><p:sldId id="259" r:id="rId5"/></p:sldIdLst>'
            f'<p:sldSz cx="{W16}" cy="{H9}"/><p:notesSz cx="6858000" cy="9144000"/>'
            '<p:defaultTextStyle><a:lvl1pPr><a:defRPr sz="1800"/></a:lvl1pPr></p:defaultTextStyle></p:presentation>')
    ct = """<?xml version="1.0" encoding="UTF-8"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/>
<Default Extension="png" ContentType="image/png"/>
<Override PartName="/ppt/presentation.xml" ContentType="application/vnd.openxmlformats-officedocument.presentationml.presentation.main+xml"/></Types>"""
    slide_rels = lambda layout, more=(): rels_xml([("rIdL", "slideLayout", f"../slideLayouts/{layout}", False)] + list(more))
    entries = [
        ("[Content_Types].xml", ct),
        ("_rels/.rels", rels_xml([("rId1", "officeDocument", "ppt/presentation.xml", False)])),
        ("docProps/core.xml", CORE.format(title="Quarterly Review")),
        ("ppt/presentation.xml", pres),
        ("ppt/_rels/presentation.xml.rels", rels_xml([("rIdM", "slideMaster", "slideMasters/slideMaster1.xml", False)]
                                                     + [(f"rId{i + 2}", "slide", f"slides/slide{i + 1}.xml", False) for i in range(4)])),
        ("ppt/theme/theme1.xml", theme),
        ("ppt/slideMasters/slideMaster1.xml", master),
        ("ppt/slideMasters/_rels/slideMaster1.xml.rels", rels_xml([("rId1", "slideLayout", "../slideLayouts/slideLayout1.xml", False),
                                                                   ("rIdT", "theme", "../theme/theme1.xml", False),
                                                                   ("rIdLogo", "image", "../media/logo.png", False)])),
        ("ppt/slideLayouts/slideLayout1.xml", layout_title),
        ("ppt/slideLayouts/_rels/slideLayout1.xml.rels", layout_rels),
        ("ppt/slideLayouts/slideLayout2.xml", layout_content),
        ("ppt/slideLayouts/_rels/slideLayout2.xml.rels", layout_rels),
        ("ppt/slides/slide1.xml", s1),
        ("ppt/slides/_rels/slide1.xml.rels", slide_rels("slideLayout1.xml", [("rIdN", "notesSlide", "../notesSlides/notesSlide1.xml", False)])),
        ("ppt/slides/slide2.xml", s2),
        ("ppt/slides/_rels/slide2.xml.rels", slide_rels("slideLayout2.xml", [
            ("rIdPic", "image", "../media/chart.png", False), ("rIdWeb", "image", "http://example.invalid/pixel.png", True),
            ("rIdEscape", "image", "../../../../etc/passwd", False), ("rIdChart", "chart", "../charts/chart1.xml", False)])),
        ("ppt/slides/slide3.xml", s3),
        ("ppt/slides/_rels/slide3.xml.rels", slide_rels("slideLayout2.xml")),
        ("ppt/slides/slide4.xml", s4),
        ("ppt/slides/_rels/slide4.xml.rels", slide_rels("slideLayout2.xml")),
        ("ppt/notesSlides/notesSlide1.xml", notes),
        ("ppt/media/logo.png", png(6, 4, (0xc0, 0x50, 0x4d))),
        ("ppt/media/chart.png", png(8, 6, (0x4f, 0x81, 0xbd))),
        ("ppt/media/huge.png", png_header_only(100000, 100000)),
    ]
    return make_zip(entries)


def pptx_many_shapes():
    shapes = "".join(sp(f"S{i}", para(f"Box {i}"), xfrm=(i * 1000, 0, 1000, 1000)) for i in range(2000))
    entries = [
        ("[Content_Types].xml", "<Types/>"),
        ("ppt/presentation.xml", f'<p:presentation {P_NS}><p:sldIdLst><p:sldId id="256" r:id="rId2"/></p:sldIdLst></p:presentation>'),
        ("ppt/_rels/presentation.xml.rels", rels_xml([("rId2", "slide", "slides/slide1.xml", False)])),
        ("ppt/slides/slide1.xml", slide_xml(shapes)),
    ]
    return make_zip(entries)


# ---------------------------------------------------------------- odt
ODF_NS = ('xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0" '
          'xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" '
          'xmlns:draw="urn:oasis:names:tc:opendocument:xmlns:drawing:1.0" xmlns:fo="urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0" '
          'xmlns:xlink="http://www.w3.org/1999/xlink" xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:meta="urn:oasis:names:tc:opendocument:xmlns:meta:1.0" '
          'xmlns:svg="urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0" office:version="1.3"')


def odf(mime, content, styles=None, meta=None, extra=()):
    entries = [("mimetype", mime),
               ("META-INF/manifest.xml", '<?xml version="1.0"?><manifest:manifest xmlns:manifest="urn:oasis:names:tc:opendocument:xmlns:manifest:1.0"/>'),
               ("content.xml", content)]
    if styles:
        entries.append(("styles.xml", styles))
    if meta:
        entries.append(("meta.xml", meta))
    entries += list(extra)
    buf = io.BytesIO()
    with zipfile.ZipFile(buf, "w") as z:
        for i, (name, data) in enumerate(entries):
            info = zipfile.ZipInfo(name, date_time=FIXED_TIME)
            info.compress_type = zipfile.ZIP_STORED if i == 0 else zipfile.ZIP_DEFLATED
            z.writestr(info, data if isinstance(data, bytes) else data.encode())
    return buf.getvalue()


def odt():
    styles = f"""<?xml version="1.0" encoding="UTF-8"?><office:document-styles {ODF_NS}><office:styles>
<style:style style:name="Heading_20_1" style:display-name="Heading 1" style:family="paragraph" style:default-outline-level="1"/>
<style:style style:name="Title" style:family="paragraph"/>
<style:style style:name="Strong_20_Emphasis" style:display-name="Strong Emphasis" style:family="text"><style:text-properties fo:font-weight="bold"/></style:style>
<text:list-style style:name="Numbering_20_123"><text:list-level-style-number text:level="1" style:num-format="1"/></text:list-style>
</office:styles></office:document-styles>"""
    content = f"""<?xml version="1.0" encoding="UTF-8"?><office:document-content {ODF_NS}>
<office:scripts><office:script>alert(1)</office:script></office:scripts>
<office:automatic-styles>
<style:style style:name="T1" style:family="text"><style:text-properties fo:font-style="italic"/></style:style>
<style:style style:name="P1" style:family="paragraph" style:parent-style-name="Title"/>
</office:automatic-styles>
<office:body><office:text>
<text:tracked-changes>
<text:changed-region text:id="ct1"><text:deletion><office:change-info><dc:creator>S. Tan</dc:creator><dc:date>2026-10-01T10:00:00</dc:date></office:change-info><text:p>removed words</text:p></text:deletion></text:changed-region>
<text:changed-region text:id="ct2"><text:insertion><office:change-info><dc:creator>S. Tan</dc:creator></office:change-info></text:insertion></text:changed-region>
</text:tracked-changes>
<text:p text:style-name="P1">Trip report</text:p>
<text:h text:outline-level="2">Where we went</text:h>
<text:p>We visited   <text:span text:style-name="Strong_20_Emphasis">Penang</text:span> and <text:span text:style-name="T1">Ipoh</text:span>.<text:s text:c="2"/>Two<text:tab/>tabbed<text:line-break/>new line<text:change text:change-id="ct1"/><text:change-start text:change-id="ct2"/> added later<text:change-end text:change-id="ct2"/><text:note text:note-class="footnote"><text:note-citation>1</text:note-citation><text:note-body><text:p>Footnote text</text:p></text:note-body></text:note><office:annotation><dc:creator>S. Tan</dc:creator><dc:date>2026-10-02T09:00:00</dc:date><text:p>Check dates</text:p></office:annotation></text:p>
<text:list text:style-name="Numbering_20_123"><text:list-item><text:p>Book hotel</text:p></text:list-item><text:list-item><text:p>Pack</text:p><text:list><text:list-item><text:p>Charger</text:p></text:list-item></text:list></text:list-item></text:list>
<text:list><text:list-item><text:p>Bullet one</text:p></text:list-item></text:list>
<table:table table:name="Costs"><table:table-column table:number-columns-repeated="3"/>
<table:table-row><table:table-cell><text:p>Item</text:p></table:table-cell><table:table-cell><text:p>Cost</text:p></table:table-cell><table:table-cell table:number-columns-repeated="1000"/></table:table-row>
<table:table-row><table:table-cell><text:p>Hotel</text:p></table:table-cell><table:table-cell table:number-columns-spanned="1"><text:p>300</text:p></table:table-cell><table:covered-table-cell/></table:table-row>
<table:table-row table:number-rows-repeated="100000"><table:table-cell table:number-columns-repeated="1024"/></table:table-row>
</table:table>
<text:p><draw:frame draw:name="Photo" svg:width="5.08cm" svg:height="3.81cm"><draw:image xlink:href="Pictures/photo.png" xlink:type="simple"/></draw:frame>Caption &amp; &lt;b&gt;not bold&lt;/b&gt;</text:p>
<text:p><draw:frame svg:width="2in"><draw:image xlink:href="http://example.invalid/track.png"/></draw:frame></text:p>
</office:text></office:body></office:document-content>"""
    meta = f"""<?xml version="1.0" encoding="UTF-8"?><office:document-meta {ODF_NS}><office:meta>
<meta:generator>LibreOffice/24.8.2.1$Linux_X86_64 LibreOffice_project/0f794b6e</meta:generator>
<dc:title>Trip report</dc:title><meta:initial-creator>A. Rahman</meta:initial-creator><dc:creator>S. Tan</dc:creator>
<meta:creation-date>2026-09-20T08:00:00</meta:creation-date><dc:date>2026-10-02T09:30:00</dc:date></office:meta></office:document-meta>"""
    return odf("application/vnd.oasis.opendocument.text", content, styles, meta, [("Pictures/photo.png", png(5, 4, (0xc5, 0x8c, 0xff)))])


def odt_repeat_bomb():
    content = f"""<?xml version="1.0" encoding="UTF-8"?><office:document-content {ODF_NS}><office:body><office:text>
<table:table><table:table-row table:number-rows-repeated="1000000"><table:table-cell table:number-columns-repeated="1000000"><text:p>x</text:p></table:table-cell></table:table-row></table:table>
<text:p><text:s text:c="999999999"/>end</text:p></office:text></office:body></office:document-content>"""
    return odf("application/vnd.oasis.opendocument.text", content)


# ---------------------------------------------------------------- epub
def epub(encrypted=False):
    xhtml = lambda body, doctype="<!DOCTYPE html>": (
        f'<?xml version="1.0" encoding="UTF-8"?>{doctype}<html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops">'
        f'<head><title>T</title><style>p {{ color: red }}</style><script>alert(1)</script></head><body>{body}</body></html>')
    cover = xhtml('<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" viewBox="0 0 600 800">'
                  '<image width="600" height="800" xlink:href="../Images/cover.png"/></svg>')
    ch1 = xhtml('<h1>Chapter&nbsp;One</h1><p>It was a <b>dark</b> and <i>stormy</i> night&mdash;the lamp [&x;] flickered.</p>'
                '<p><img src="../Images/pic%201.png" alt="The lamp" width="400"/></p>'
                '<ul><li>Oil</li><li>Wick</li></ul><p><a href="http://example.invalid/">A link</a></p>',
                doctype='<!DOCTYPE html [<!ENTITY x SYSTEM "http://example.invalid/steal">]>')
    ch2 = xhtml('<h2>Chapter Two</h2><p>Morning came.</p><table><tr><th>Day</th><th>Miles</th></tr><tr><td>1</td><td>12</td></tr></table>'
                '<p>Broken <b>markup</p><p>after & the break</p>')
    opf = """<?xml version="1.0" encoding="UTF-8"?><package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="id">
<metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:identifier id="id">urn:uuid:fixture</dc:identifier><dc:title>The Lamp</dc:title>
<dc:creator>A. Writer</dc:creator><dc:date>2026-03-01</dc:date><meta property="dcterms:modified">2026-10-01T00:00:00Z</meta><meta name="cover" content="cover-img"/></metadata>
<manifest><item id="cover" href="Text/cover.xhtml" media-type="application/xhtml+xml"/>
<item id="c1" href="Text/Chapter%201.xhtml" media-type="application/xhtml+xml"/>
<item id="c2" href="Text/ch2.xhtml" media-type="application/xhtml+xml"/>
<item id="css" href="Styles/style.css" media-type="text/css"/>
<item id="cover-img" href="Images/cover.png" media-type="image/png" properties="cover-image"/>
<item id="pic" href="Images/pic 1.png" media-type="image/png"/></manifest>
<spine><itemref idref="cover"/><itemref idref="c1"/><itemref idref="c2"/><itemref idref="missing"/><itemref idref="css"/></spine></package>"""
    container = """<?xml version="1.0"?><container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container">
<rootfiles><rootfile full-path="OEBPS/content.opf" media-type="application/oebps-package+xml"/></rootfiles></container>"""
    entries = [("mimetype", "application/epub+zip"), ("META-INF/container.xml", container), ("OEBPS/content.opf", opf),
               ("OEBPS/Text/cover.xhtml", cover), ("OEBPS/Text/Chapter 1.xhtml", ch1), ("OEBPS/Text/ch2.xhtml", ch2),
               ("OEBPS/Styles/style.css", "p { margin: 0 }"), ("OEBPS/Images/cover.png", png(6, 8, (0x1f, 0x2a, 0x44))),
               ("OEBPS/Images/pic 1.png", png(4, 4, (0xff, 0xc5, 0x3d)))]
    if encrypted:
        entries.append(("META-INF/encryption.xml", """<?xml version="1.0"?><encryption xmlns="urn:oasis:names:tc:opendocument:xmlns:container" xmlns:enc="http://www.w3.org/2001/04/xmlenc#">
<enc:EncryptedData><enc:EncryptionMethod Algorithm="http://www.w3.org/2001/04/xmlenc#aes128-cbc"/><enc:CipherData><enc:CipherReference URI="OEBPS/Text/ch2.xhtml"/></enc:CipherData></enc:EncryptedData></encryption>"""))
    buf = io.BytesIO()
    with zipfile.ZipFile(buf, "w") as z:
        for i, (name, data) in enumerate(entries):
            info = zipfile.ZipInfo(name, date_time=FIXED_TIME)
            info.compress_type = zipfile.ZIP_STORED if i == 0 else zipfile.ZIP_DEFLATED
            z.writestr(info, data if isinstance(data, bytes) else data.encode())
    return buf.getvalue()


# ---------------------------------------------------------------- rtf
def rtf():
    return (r"{\rtf1\ansi\ansicpg1252\deff0{\fonttbl{\f0\fswiss Calibri;}{\f1\fnil\fcharset2 Symbol;}}"
            r"{\colortbl;\red192\green0\blue0;}"
            r"{\stylesheet{\s0 Normal;}{\s1\b\fs32 heading 1;}{\s2 heading 2;}}"
            r"{\info{\title Letter to the team}{\author A. Rahman}{\operator S. Tan}{\creatim\yr2026\mo10\dy30\hr16\min45}}"
            r"{\header \pard Confidential header\par}{\footer \pard Page footer\par}"
            r"\pard\s1\b Letter to the team\b0\par"
            r"\pard Dear team, we finished \b 0.8%\b0  above target in {\i Q3}. Caf\'e9 talk \u8212\'97 on Friday.{\v hidden note}\par"
            r"{\*\atnid ST}{\*\atnauthor S. Tan}\chatn{\*\annotation{\*\atnref 1}\pard\plain Check the number}"
            r"{\pict\pngblip\picw10\pich10 89504e470d0a1a0a0000000d49484452}"
            r"\pard\s2 Next steps\par"
            r"{\listtext\pard\plain\f1 \'b7\tab}\pard\ls1\ilvl0 Review pricing\par"
            r"{\listtext\pard\plain\f1 \'b7\tab}\pard\ls1\ilvl0 Roll out scanning\par"
            r"\pard\trowd\cellx3000\cellx6000\pard\intbl Region\cell Revenue\cell\row"
            r"\trowd\cellx3000\cellx6000\pard\intbl East\cell 9,119\cell\row"
            r"\pard Thanks{\deleted , everyone}!\par"
            r"\pard Tom & Jerry <script>alert(1)</script> \{braces\}\par}").encode("ascii")


def rtf_deep():
    return b"{\\rtf1 " + b"{" * 100000 + b"x" + b"}" * 100000 + b"}"


def main():
    os.makedirs(OUT, exist_ok=True)
    rnd = random.Random(42)
    print("Writing fixtures to", os.path.normpath(OUT))
    sales = xlsx()
    write("sales.xlsx", sales)
    write("macro.xlsm", xlsx(macro=True))
    write("report.docx", docx())
    write("budget.ods", ods())
    write("binary.xlsb", xlsb())
    write("manual.pdf", pdf())
    write("data.csv", '﻿Name,City,Note\nAna,Kuala Lumpur,"says ""hi"", twice"\nBen,Penang,\n'.encode())
    write("data.tsv", b"Name\tScore\nAna\t91\nBen\t78\n")
    write("notes.md", b"# Packing list\n\nPack **light**, *one* bag.\n\n- Charger\n- ID\n\n1. Leave at 08:30\n\n<script>alert(1)</script>\n")
    write("config.json", b'{"app":"DocReader","offline":true,"limits":{"cells":200000}}')
    write("feed.xml", b'<?xml version="1.0"?><feed><title>Updates</title></feed>')
    write("readme.txt", "Plain text with unicode: café, 日本.\n".encode())
    write("pictures.docx", docx_pictures())
    write("table.docx", docx_table())
    write("deck.pptx", pptx())
    write("story.odt", odt())
    write("book.epub", epub())
    write("letter.rtf", rtf())
    xls_files()
    # hostile
    write("hostile_wrong_ext.pdf", sales)  # really an xlsx
    write("hostile_zip_bomb.xlsx", zip_bomb())
    write("hostile_lying_zip.docx", lying_zip())
    write("hostile_truncated.xlsx", sales[: len(sales) // 2])
    write("hostile_random.docx", bytes(rnd.getrandbits(8) for _ in range(4096)))
    write("hostile_empty.docx", b"")
    write("hostile_deep.docx", deep_docx())
    write("hostile_xxe.docx", xxe_docx())
    write("hostile_ods_bomb.ods", ods_bomb())
    write("hostile_xlsb_bad_rel.xlsb", xlsb(rel_ok=False))
    write("hostile_xlsb_huge_record.xlsb", xlsb(huge_record=True))
    write("hostile_many_shapes.pptx", pptx_many_shapes())
    write("hostile_odt_repeat.odt", odt_repeat_bomb())
    write("hostile_drm.epub", epub(encrypted=True))
    write("hostile_deep.rtf", rtf_deep())
    write("hostile_exe.docx", b"MZ\x90\x00" + bytes(rnd.getrandbits(8) for _ in range(1020)))


if __name__ == "__main__":
    sys.exit(main())
