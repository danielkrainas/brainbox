#!/usr/bin/env python3
"""Generate self-contained demo learning catalogs under examples/.

    python3 examples/make-demo.py

Produces two catalogs from two made-up publishers:

  examples/demo/          "Brainbox Starter" — the built-in catalog in debug
                          builds (see examples/launcher.json). One module of
                          every type: article (markdown and HTML), video, quiz,
                          sandboxed HTML and external.
  examples/demo-science/  "Backyard Science Club" — a second publisher to add
                          from Settings → Catalogs (or a brainbox://add link)
                          to try multi-catalog mode. It reuses the id
                          "water-cycle" on purpose: ids only need to be unique
                          per catalog.

The video is made with ffmpeg if it's installed; otherwise that module is
left out. Everything uses *relative* paths, so a folder works straight from
disk or uploaded to any static host as-is. Standard library only.
"""

import hashlib
import json
import zipfile
import shutil
import subprocess
from pathlib import Path

EXAMPLES = Path(__file__).resolve().parent
STARTER = EXAMPLES / "demo"
SCIENCE = EXAMPLES / "demo-science"

# ---------------------------------------------------------------- artwork


def banner_svg(title, hue, glyph):
    return f"""<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 640 360">
  <defs><linearGradient id="g" x1="0" y1="0" x2="1" y2="1">
    <stop offset="0" stop-color="hsl({hue} 65% 52%)"/><stop offset="1" stop-color="hsl({(hue + 40) % 360} 60% 30%)"/>
  </linearGradient></defs>
  <rect width="640" height="360" fill="url(#g)"/>
  <g fill="none" stroke="rgba(255,255,255,.28)" stroke-width="10" stroke-linecap="round" stroke-linejoin="round">{glyph}</g>
</svg>
"""


def icon_svg(hue, glyph):
    return f"""<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 640 360">
  <rect width="640" height="360" fill="hsl({hue} 60% 45%)"/>
  <g fill="none" stroke="#fff" stroke-width="12" stroke-linecap="round" stroke-linejoin="round">{glyph}</g>
</svg>
"""


GLYPHS = {
    "leaf": '<path d="M420 80c-160 0-240 100-240 200 100 0 240-60 240-200z"/><path d="M180 280 340 150"/>',
    "drop": '<path d="M320 60c60 90 110 150 110 200a110 110 0 0 1-220 0c0-50 50-110 110-200z"/>',
    "pie": '<circle cx="320" cy="170" r="110"/><path d="M320 60v110h110"/>',
    "count": '<path d="M200 110v130M260 110v130M320 110v130M380 110v130"/><path d="M180 230 400 120"/>',
    "shapes": '<rect x="150" y="90" width="120" height="120" rx="10"/><circle cx="430" cy="150" r="65"/><path d="M300 270l60-100 60 100z"/>',
    "globe": '<circle cx="320" cy="170" r="110"/><path d="M210 170h220M320 60c-50 60-50 160 0 220M320 60c50 60 50 160 0 220"/>',
    "bug": '<ellipse cx="320" cy="190" rx="70" ry="95"/><path d="M320 95v-30M250 150l-60-30M390 150l60-30M250 220l-60 20M390 220l60 20"/>',
}

# ---------------------------------------------------------------- content

HALVES_MD = """# Halves and quarters

Cut a pizza straight down the middle and you get **two halves**. Each half is
written **1/2**: one part out of two equal parts.

Cut each half in half again and you have **four quarters**. Each is **1/4**.

| Pieces | Each piece is |
|---|---|
| 2 | 1/2 |
| 4 | 1/4 |

Two quarters make the same amount as one half: **2/4 = 1/2**.
"""

PLANTS_MD = """# How plants drink water

Plants don't have mouths, but they still need to drink. Here's how they do it.

## Roots soak it up

A plant's **roots** spread out through the soil. They are covered in tiny
*root hairs* that soak up water, a bit like a sponge.

## Up the stem

Inside the stem are thin tubes called **xylem**. Water climbs up these tubes
all the way to the leaves.

## Out through the leaves

Leaves have tiny holes called **stomata**. Some water escapes through them as
vapour. This is called *transpiration*, and it pulls more water up behind it.

> Try it: put a white flower in a glass of coloured water. Check it tomorrow!
"""

WATER_CYCLE_HTML = """<h1>The water cycle</h1>
<p>The water you drink today might once have been in a dinosaur's puddle. Water
moves around our planet in a never-ending loop called the <strong>water cycle</strong>.</p>
<ol>
  <li><strong>Evaporation.</strong> The sun warms oceans and lakes, and water rises as vapour.</li>
  <li><strong>Condensation.</strong> High up it cools and forms clouds.</li>
  <li><strong>Precipitation.</strong> Clouds get heavy and water falls as rain or snow.</li>
  <li><strong>Collection.</strong> It gathers in rivers, lakes and oceans, and the cycle starts again.</li>
</ol>
"""

# Quiz format: see README.md (Module types) and src-tauri/src/quiz.rs.
FRACTIONS_QUIZ = {
    "title": "Fractions check",
    "shuffle": False,
    "questions": [
        {
            "id": "q1",
            "type": "single",
            "prompt": "A pizza is cut into 4 equal slices. You eat 1. What fraction did you eat?",
            "choices": ["1/2", "1/4", "1/3", "4/1"],
            "answer": 1,
            "explain": "1 slice out of 4 equal slices is one quarter: 1/4.",
        },
        {
            "id": "q2",
            "type": "single",
            "prompt": "Which is bigger?",
            "choices": ["1/2", "1/8"],
            "answer": 0,
            "explain": "Halves are bigger pieces than eighths.",
        },
        {
            "id": "q3",
            "type": "multiple",
            "prompt": "Which of these are equal to 1/2?",
            "choices": ["2/4", "3/6", "2/3", "4/8"],
            "answer": [0, 1, 3],
        },
        {
            "id": "q4",
            "type": "text",
            "prompt": "What is 1/4 + 1/4? (Write it as a fraction.)",
            "answer": ["2/4", "1/2"],
        },
    ],
}

# HTML module API: a sandboxed module reports to the shell with postMessage.
SHAPES_HTML = """<!doctype html>
<html lang="en"><head><meta charset="utf-8"><title>Shape sorter</title>
<style>
  body { font: 18px/1.4 system-ui, sans-serif; margin: 0; padding: 32px; background: #fdf8ef; color: #2b2b2b; text-align: center; }
  h1 { margin: 0 0 6px; } p { margin: 0 0 24px; color: #666; }
  .row { display: flex; gap: 20px; justify-content: center; flex-wrap: wrap; }
  button { border: 0; background: none; cursor: pointer; padding: 6px; border-radius: 12px; }
  button:hover { background: #0001; } button.done { opacity: .25; pointer-events: none; }
  #msg { margin-top: 28px; font-weight: 700; min-height: 1.4em; }
</style></head>
<body>
  <h1>Shape sorter</h1>
  <p id="ask"></p>
  <div class="row" id="shapes"></div>
  <div id="msg"></div>
<script>
  // Brainbox module API (draft): tell the shell how we're doing.
  const report = (type, data = {}) => parent.postMessage({ brainbox: 1, type, ...data }, '*');
  const shapes = {
    circle: '<circle cx="50" cy="50" r="40" fill="#e9604a"/>',
    square: '<rect x="12" y="12" width="76" height="76" rx="6" fill="#3a8fd9"/>',
    triangle: '<path d="M50 10 92 88H8z" fill="#3fb68b"/>',
    star: '<path d="m50 8 12 30h32l-26 20 10 32-28-19-28 19 10-32L6 38h32z" fill="#f0b429"/>',
  };
  const order = Object.keys(shapes).sort(() => Math.random() - .5);
  let i = 0, misses = 0;
  const box = document.getElementById('shapes');
  for (const name of Object.keys(shapes)) {
    const b = document.createElement('button');
    b.innerHTML = `<svg width="100" height="100" viewBox="0 0 100 100">${shapes[name]}</svg>`;
    b.onclick = () => pick(name, b);
    box.appendChild(b);
  }
  function ask() { document.getElementById('ask').textContent = `Find the ${order[i]}!`; }
  function pick(name, b) {
    const msg = document.getElementById('msg');
    if (name !== order[i]) { misses++; msg.textContent = 'Not quite, try again!'; return; }
    b.classList.add('done'); i++;
    report('progress', { value: i / order.length });
    if (i === order.length) {
      const score = order.length / (order.length + misses);
      document.getElementById('ask').textContent = 'All sorted!';
      msg.textContent = `Great job! Score: ${Math.round(score * 100)}%`;
      report('complete', { score });
    } else { msg.textContent = 'Yes!'; ask(); }
  }
  report('ready');
  ask();
</script>
</body></html>
"""

BUGS_MD = """# Minibeast hunt

Grab a magnifying glass and head outside. Look:

- **Under stones and logs** — woodlice, beetles and centipedes like it dark and damp.
- **On leaves** — aphids, ladybirds and caterpillars.
- **In the air** — bees, hoverflies and butterflies near flowers.

Count how many *different* minibeasts you find in 10 minutes. Remember to put
every stone and log back where it was!
"""

# ---------------------------------------------------------------- building


def text_pdf(title, lines):
    """A one-page A4 PDF of plain text lines (ASCII), for printables."""
    def esc(t):
        return t.replace("\\", "\\\\").replace("(", "\\(").replace(")", "\\)")
    ops = ["BT", "/F1 22 Tf", "60 780 Td", f"({esc(title)}) Tj", "/F1 13 Tf", "0 -40 Td"]
    for line in lines:
        ops += [f"({esc(line)}) Tj", "0 -30 Td"]
    ops.append("ET")
    stream = "\n".join(ops)
    objs = [
        "<< /Type /Catalog /Pages 2 0 R >>",
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>",
        f"<< /Length {len(stream)} >>\nstream\n{stream}\nendstream",
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
    ]
    out, offsets = "%PDF-1.4\n", []
    for i, o in enumerate(objs, 1):
        offsets.append(len(out))
        out += f"{i} 0 obj\n{o}\nendobj\n"
    xref = len(out)
    out += f"xref\n0 {len(objs) + 1}\n0000000000 65535 f \n" + "".join(f"{o:010d} 00000 n \n" for o in offsets)
    out += f"trailer\n<< /Size {len(objs) + 1} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n"
    return out


WORKSHEET = [
    "Name: ______________________",
    "",
    "1. What is half of 8?            ______",
    "2. What is half of 20?           ______",
    "3. What is a quarter of 12?      ______",
    "4. Draw a circle and shade one half of it.",
    "5. Which is bigger: 1/2 or 1/4?  ______",
]
WORKSHEET_KEY = [
    "1. 4",
    "2. 10",
    "3. 3",
    "4. Any circle split into two equal parts with one part shaded.",
    "   Give the mark if the parts look about equal.",
    "5. 1/2",
    "",
    "5 marks in all. 3 or more to pass.",
]


def make_video(path):
    """A 12-second counting video (needs ffmpeg). Returns whether it worked."""
    if not shutil.which("ffmpeg"):
        return False
    path.parent.mkdir(parents=True, exist_ok=True)
    # A moving test pattern with beeps; no fonts needed. H.264/AAC in MP4
    # plays in every platform's webview (WebM/VP9 doesn't on macOS).
    cmd = [
        "ffmpeg", "-y", "-loglevel", "error",
        "-f", "lavfi", "-i", "testsrc2=size=640x360:rate=24:duration=12",
        "-f", "lavfi", "-i", "sine=frequency=440:beep_factor=4:duration=12",
        "-c:v", "libx264", "-pix_fmt", "yuv420p", "-profile:v", "main", "-crf", "30",
        "-c:a", "aac", "-b:a", "64k", "-movflags", "+faststart", "-shortest", str(path),
    ]
    return subprocess.run(cmd).returncode == 0


def write(root, rel, text):
    p = root / rel
    p.parent.mkdir(parents=True, exist_ok=True)
    p.write_text(text)


def art(root, mid, title, hue, glyph):
    write(root, f"art/{mid}-banner.svg", banner_svg(title, hue, GLYPHS[glyph]))
    write(root, f"art/{mid}-icon.svg", icon_svg(hue, GLYPHS[glyph]))
    return {"banner": f"art/{mid}-banner.svg", "icon": f"art/{mid}-icon.svg"}


def build(root, meta, modules, courses=()):
    """Modules with a "_course" id go into that course (in list order); the
    rest stay top-level. A module with "_package" has its "_files" zipped
    into that file (paths inside the zip) and gets a "package" entry."""
    if root.exists():
        shutil.rmtree(root)
    root.mkdir(parents=True)
    write(root, "art/catalog-icon.svg", icon_svg(meta.pop("_hue"), GLYPHS[meta.pop("_glyph")]))
    out = []
    for m in modules:
        m = dict(m)
        files = m.pop("_files", {})
        package = m.pop("_package", None)
        if package:
            zp = root / package
            zp.parent.mkdir(parents=True, exist_ok=True)
            with zipfile.ZipFile(zp, "w", zipfile.ZIP_DEFLATED) as z:
                for rel, text in files.items():
                    z.writestr(rel, text)
            data = zp.read_bytes()
            m["package"] = {"url": package, "sha256": hashlib.sha256(data).hexdigest(), "size": len(data)}
            files = {}
        for rel, text in files.items():
            write(root, rel, text)
        video = m.pop("_video", None)
        if video and not make_video(root / video):
            print(f"  skipped {m['id']} (ffmpeg not found)")
            continue
        hue, glyph = m.pop("_art")
        out.append({**m, **art(root, m["id"], m["title"], hue, glyph)})
    course_list = []
    for c in courses:
        c = dict(c)
        hue, glyph = c.pop("_art")
        mine = [m for m in out if m.get("_course") == c["id"]]
        course_list.append({**c, **art(root, "course-" + c["id"], c["title"], hue, glyph), "modules": mine})
    for m in out:
        m.pop("_course", None)
    loose = [m for m in out if not any(m in c["modules"] for c in course_list)]
    catalog = {"version": "2026-11-28", **meta, "icon": "art/catalog-icon.svg"}
    if course_list:
        catalog["courses"] = course_list
    catalog["modules"] = loose
    (root / "catalog.json").write_text(json.dumps(catalog, indent=2) + "\n")
    print(f"wrote {root / 'catalog.json'} ({len(out)} modules, {len(course_list)} courses)")


STARTER_META = {
    "name": "Brainbox Starter",
    "publisher": "Brainbox",
    "description": "A sampler with one module of every kind Brainbox can run, and two short courses.",
    "website": "https://example.com/brainbox",
    "accent": "#3fb68b",
    "_hue": 155, "_glyph": "leaf",
}

STARTER_COURSES = [
    {
        "id": "water", "title": "Where water goes", "subject": "Science", "ages": "7-11",
        "description": "From roots to rain clouds: two short reads about how water moves.",
        "_art": (190, "drop"),
    },
    {
        "id": "fractions", "title": "Fractions: halves and quarters", "subject": "Math", "ages": "8-10",
        "description": "Read about halves and quarters, check what you know, then explore further.",
        "_art": (20, "pie"),
    },
]

STARTER_MODULES = [
    {
        "id": "plants-drink", "_course": "water", "title": "How plants drink water", "type": "article", "entry": "articles/plants.md",
        "description": "Roots, stems and leaves: follow a drop of water through a plant.",
        "subject": "Science", "ages": "7-10", "estimatedMinutes": 5, "tags": ["plants", "reading"], "featured": True,
        "_files": {"articles/plants.md": PLANTS_MD}, "_art": (120, "leaf"),
    },
    {
        "id": "water-cycle", "_course": "water", "title": "The water cycle", "type": "article", "entry": "articles/water-cycle.html",
        "description": "Evaporation, condensation, precipitation and collection.",
        "subject": "Science", "ages": "8-11", "estimatedMinutes": 5, "tags": ["weather"],
        "_files": {"articles/water-cycle.html": WATER_CYCLE_HTML}, "_art": (200, "drop"),
    },
    {
        "id": "fractions-halves", "_course": "fractions", "title": "Halves and quarters", "type": "article", "entry": "articles/halves.md",
        "description": "What 1/2 and 1/4 mean, with pizza.",
        "subject": "Math", "ages": "8-10", "estimatedMinutes": 3, "tags": ["fractions", "reading"],
        "_files": {"articles/halves.md": HALVES_MD}, "_art": (15, "pie"),
    },
    {
        "id": "fractions-check", "_course": "fractions", "title": "Fractions check", "type": "quiz", "entry": "quizzes/fractions.json",
        "description": "Four quick questions on halves and quarters.",
        "subject": "Math", "ages": "8-10", "estimatedMinutes": 5, "tags": ["fractions"], "featured": True,
        "completion": {"mode": "score", "pass": 0.75},
        "_files": {"quizzes/fractions.json": json.dumps(FRACTIONS_QUIZ, indent=2) + "\n"}, "_art": (20, "pie"),
    },
    {
        "id": "fractions-worksheet", "_course": "fractions", "title": "Fractions worksheet", "type": "printable",
        "entry": "printables/fractions-worksheet.pdf", "answerKey": "printables/fractions-worksheet-key.pdf", "points": 5,
        "description": "Print it, fill it in with a pencil, and hand it to a grown-up to check.",
        "subject": "Math", "ages": "8-10", "estimatedMinutes": 10, "tags": ["fractions", "worksheet"],
        "completion": {"mode": "graded", "pass": 0.6},
        "_files": {
            "printables/fractions-worksheet.pdf": text_pdf("Fractions worksheet", WORKSHEET),
            "printables/fractions-worksheet-key.pdf": text_pdf("Fractions worksheet: answer key", WORKSHEET_KEY),
        },
        "_art": (25, "pie"),
    },
    {
        "id": "counting-video", "title": "Count along", "type": "video", "entry": "media/count-along.mp4",
        "description": "Count the beeps with us. (A generated test video.)",
        "subject": "Math", "ages": "4-6", "estimatedMinutes": 1,
        "_video": "media/count-along.mp4", "_art": (45, "count"),
    },
    {
        "id": "shape-sorter", "title": "Shape sorter", "type": "html", "entry": "index.html",
        "description": "Find each shape. An interactive module that reports its score to Brainbox, shipped as a zip package.",
        "subject": "Math", "ages": "4-6", "estimatedMinutes": 3, "tags": ["shapes", "interactive"],
        "completion": {"mode": "score", "pass": 0.5},
        "_package": "packages/shape-sorter.zip",
        "_files": {"index.html": SHAPES_HTML}, "_art": (280, "shapes"),
    },
    {
        "id": "fractions-wiki", "_course": "fractions", "title": "Fractions on Wikipedia", "type": "external", "entry": "https://en.wikipedia.org/wiki/Fraction",
        "description": "Read more about fractions. Opens in your web browser.",
        "subject": "Math", "ages": "10+", "_art": (230, "globe"),
    },
]

SCIENCE_META = {
    "name": "Backyard Science Club",
    "publisher": "Backyard Science Club",
    "description": "Outdoor science you can do this afternoon.",
    "accent": "#d9822b",
    "_hue": 30, "_glyph": "bug",
}

SCIENCE_MODULES = [
    {
        "id": "minibeast-hunt", "title": "Minibeast hunt", "type": "article", "entry": "minibeasts.md",
        "description": "What lives under that stone?", "subject": "Science", "ages": "5-9", "estimatedMinutes": 15,
        "completion": {"mode": "manual"}, "_files": {"minibeasts.md": BUGS_MD}, "_art": (30, "bug"),
    },
    {
        # Same id as in the starter catalog: ids are only unique per catalog.
        "id": "water-cycle", "title": "Make a water cycle in a bag", "type": "article", "entry": "water-bag.md",
        "description": "Tape a bag of water to a sunny window and watch.", "subject": "Science", "ages": "6-10",
        "_files": {"water-bag.md": "# Water cycle in a bag\n\nPut a little water in a zip bag, seal it, and tape it to a sunny window. Over a few hours you'll see *evaporation*, *condensation* and *precipitation* happen inside!\n"},
        "_art": (190, "drop"),
    },
]


def main():
    build(STARTER, dict(STARTER_META), STARTER_MODULES, STARTER_COURSES)
    build(SCIENCE, dict(SCIENCE_META), SCIENCE_MODULES)
    print(f"\nTo try multi-catalog mode, add {SCIENCE / 'catalog.json'} in Settings → Catalogs.")


if __name__ == "__main__":
    main()
