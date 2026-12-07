#!/usr/bin/env python3
"""Turn real terminal output (ANSI colours) into a crisp SVG terminal window.

Used to make the README images from *actual* `heat` runs, never mock-ups:

    CLICOLOR_FORCE=1 heat --sample 800 > out.ansi
    python3 -I scripts/ansi2svg.py still  out.ansi  assets/demo.svg "heat"
    python3 -I scripts/ansi2svg.py movie  assets/demo-animated.svg  "heat:one.ansi" "heat throttle:two.ansi"

Every text run is positioned with an explicit x coordinate, so the columns line up
whatever monospace font the viewer falls back to.
"""

import html
import re
import sys

CHAR_W = 8.4
LINE_H = 19.0
FONT = "ui-monospace, 'SF Mono', Menlo, Consolas, 'DejaVu Sans Mono', monospace"
PAD_X = 22
TITLE_H = 40
PAD_Y = 18
BG = "#0d1117"
FG = "#c9d1d9"
BORDER = "#30363d"

SGR = re.compile(r"\x1b\[([0-9;]*)m")


def xterm256(n: int) -> str:
    base16 = [
        "#000000",
        "#cd3131",
        "#0dbc79",
        "#e5e510",
        "#2472c8",
        "#bc3fbc",
        "#11a8cd",
        "#e5e5e5",
        "#666666",
        "#f14c4c",
        "#23d18b",
        "#f5f543",
        "#3b8eea",
        "#d670d6",
        "#29b8db",
        "#ffffff",
    ]
    if n < 16:
        return base16[n]
    if n < 232:
        n -= 16
        steps = [0, 95, 135, 175, 215, 255]
        return "#%02x%02x%02x" % (steps[n // 36], steps[(n // 6) % 6], steps[n % 6])
    level = 8 + (n - 232) * 10
    return "#%02x%02x%02x" % (level, level, level)


def parse_line(line: str):
    """Return a list of (column, text, color, bold, dim) runs."""
    runs = []
    color, bold, dim = None, False, False
    col = 0
    pos = 0
    for match in SGR.finditer(line):
        chunk = line[pos : match.start()]
        if chunk:
            runs.append((col, chunk, color, bold, dim))
            col += len(chunk)
        codes = [c for c in match.group(1).split(";") if c != ""] or ["0"]
        i = 0
        while i < len(codes):
            c = int(codes[i])
            if c == 0:
                color, bold, dim = None, False, False
            elif c == 1:
                bold = True
            elif c == 2:
                dim = True
            elif c == 38 and i + 2 < len(codes) and codes[i + 1] == "5":
                color = xterm256(int(codes[i + 2]))
                i += 2
            i += 1
        pos = match.end()
    tail = line[pos:]
    if tail:
        runs.append((col, tail, color, bold, dim))
    return runs


def line_svg(y: float, runs, extra: str = "") -> str:
    parts = []
    for col, text, color, bold, dim in runs:
        if not text.strip():
            continue
        fill = color or FG
        opacity = (
            ' fill-opacity="0.55"'
            if dim and not color
            else (' fill-opacity="0.45"' if dim else "")
        )
        weight = ' font-weight="700"' if bold else ""
        x = PAD_X + col * CHAR_W
        parts.append(
            f'<tspan x="{x:.1f}" fill="{fill}"{opacity}{weight}>{html.escape(text)}</tspan>'
        )
    if not parts:
        return ""
    return f'<text y="{y:.1f}" xml:space="preserve"{extra}>{"".join(parts)}</text>'


def window(width: float, height: float, body: str, style: str = "") -> str:
    return f"""<svg xmlns="http://www.w3.org/2000/svg" width="{width:.0f}" height="{height:.0f}" viewBox="0 0 {width:.0f} {height:.0f}" role="img" aria-label="heat terminal output">
<style>text{{font-family:{FONT};font-size:14px;white-space:pre}}{style}</style>
<rect x="0.5" y="0.5" width="{width - 1:.0f}" height="{height - 1:.0f}" rx="12" fill="{BG}" stroke="{BORDER}"/>
<path d="M0.5 {TITLE_H} V12.5 a12 12 0 0 1 12 -12 H{width - 12.5:.0f} a12 12 0 0 1 12 12 V{TITLE_H} Z" fill="#161b22"/>
<line x1="0.5" y1="{TITLE_H}" x2="{width - 0.5:.0f}" y2="{TITLE_H}" stroke="{BORDER}"/>
<circle cx="24" cy="20" r="6" fill="#ff5f56"/><circle cx="44" cy="20" r="6" fill="#ffbd2e"/><circle cx="64" cy="20" r="6" fill="#27c93f"/>
<text x="{width / 2:.0f}" y="25" text-anchor="middle" fill="#8b949e" style="font-size:12px">heat</text>
{body}
</svg>
"""


def read_ansi(path: str):
    with open(path, encoding="utf-8") as f:
        return f.read().rstrip("\n").split("\n")


def prompt_runs(command: str):
    return [(0, "$ ", "#7ee787", True, False), (2, command, None, True, False)]


def still(src: str, dst: str, command: str):
    lines = read_ansi(src)
    cols = max(len(SGR.sub("", l)) for l in lines)
    width = max(640.0, PAD_X * 2 + (cols + 1) * CHAR_W)
    rows = [prompt_runs(command), []] + [parse_line(l) for l in lines]
    height = TITLE_H + PAD_Y * 2 + len(rows) * LINE_H
    body = []
    for i, runs in enumerate(rows):
        y = TITLE_H + PAD_Y + (i + 1) * LINE_H - 5
        body.append(line_svg(y, runs))
    open(dst, "w", encoding="utf-8").write(window(width, height, "\n".join(body)))


def movie(dst: str, scenes):
    """scenes: [(command, ansi_path)], looped. Real frames, staggered reveal."""
    loaded = [
        (cmd, [parse_line(l) for l in read_ansi(path)], read_ansi(path))
        for cmd, path in scenes
    ]
    cols = max(len(SGR.sub("", l)) for _, _, raw in loaded for l in raw)
    width = max(640.0, PAD_X * 2 + (cols + 1) * CHAR_W)
    max_rows = max(len(runs) for _, runs, _ in loaded) + 2
    height = TITLE_H + PAD_Y * 2 + max_rows * LINE_H + 8

    type_s, line_s, hold_s, gap_s = 1.1, 0.07, 4.2, 0.5
    slots = []
    t = 0.0
    for cmd, runs, _ in loaded:
        dur = type_s + 0.3 + len(runs) * line_s + hold_s + gap_s
        slots.append((t, dur))
        t += dur
    total = t

    css = []
    body = []

    def pct(sec: float) -> str:
        return f"{max(0.0, min(100.0, sec / total * 100)):.3f}%"

    for s, ((cmd, runs, _), (start, dur)) in enumerate(zip(loaded, slots)):
        end = start + dur - gap_s
        css.append(
            f"@keyframes g{s}{{0%,{pct(start - 0.001)}{{opacity:0}}{pct(start)},{pct(end)}{{opacity:1}}"
            f"{pct(end + 0.3)},100%{{opacity:0}}}}"
            f".g{s}{{opacity:0;animation:g{s} {total:.2f}s linear infinite}}"
        )
        group = []
        # typed command: reveal by growing a clip rectangle in steps
        chars = len(cmd) + 2
        clip_w = chars * CHAR_W + 4
        css.append(
            f"@keyframes t{s}{{0%,{pct(start)}{{width:0}}{pct(start + type_s)},100%{{width:{clip_w:.1f}px}}}}"
            f".t{s}{{width:0;animation:t{s} {total:.2f}s steps({chars}) infinite}}"
        )
        group.append(
            f'<clipPath id="c{s}"><rect class="t{s}" x="{PAD_X - 2}" y="{TITLE_H}" height="{LINE_H + PAD_Y}"/></clipPath>'
        )
        y0 = TITLE_H + PAD_Y + LINE_H - 5
        group.append(f'<g clip-path="url(#c{s})">{line_svg(y0, prompt_runs(cmd))}</g>')
        for i, line_runs in enumerate(runs):
            y = TITLE_H + PAD_Y + (i + 3) * LINE_H - 5
            appear = start + type_s + 0.3 + i * line_s
            css.append(
                f"@keyframes l{s}_{i}{{0%,{pct(appear - 0.001)}{{opacity:0}}{pct(appear)},100%{{opacity:1}}}}"
                f".l{s}_{i}{{opacity:0;animation:l{s}_{i} {total:.2f}s linear infinite}}"
            )
            svg = line_svg(y, line_runs, f' class="l{s}_{i}"')
            if svg:
                group.append(svg)
        body.append(f'<g class="g{s}">' + "\n".join(group) + "</g>")

    open(dst, "w", encoding="utf-8").write(
        window(width, height, "\n".join(body), "".join(css))
    )


def main(argv):
    if len(argv) >= 5 and argv[1] == "still":
        still(argv[2], argv[3], argv[4])
    elif len(argv) >= 4 and argv[1] == "movie":
        scenes = [tuple(a.rsplit(":", 1)) for a in argv[3:]]
        movie(argv[2], scenes)
    else:
        print(__doc__)
        return 2
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
