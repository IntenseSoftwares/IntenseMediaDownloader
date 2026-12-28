"""Generate Intense Media Downloader (IMD) vector SVG master, multi-res PNGs,
Windows multi-resolution ICO, Tauri icon assets, favicon, and a visual inspection sheet.
Uses 4x supersampling (4096x4096) with exact coordinates matching public/imd-icon.svg."""

from pathlib import Path
from PIL import Image, ImageDraw

ROOT = Path(__file__).resolve().parent.parent
PUBLIC = ROOT / "public"
ASSETS = ROOT / "src" / "assets"
TAURI_ICONS = ROOT / "src-tauri" / "icons"
SCRATCH = Path(r"C:\Users\parij\.gemini\antigravity\brain\7e938df3-d773-4654-bfbf-9c6c892dacd3\scratch")

# Shared geometry on a 1024x1024 master grid (Photoshop-inspired solid dark tile)
BG = (17, 24, 39, 255)        # #111827 solid slate-obsidian
BORDER = (54, 78, 128, 255)   # #364E80 clean crisp rim
WHITE = (245, 247, 252, 255)  # #F5F7FC crisp high-contrast off-white
COBALT = (79, 118, 255, 255)  # #4F76FF Intense brand cobalt

SVG_MASTER = """<svg xmlns="http://www.w3.org/2000/svg" width="1024" height="1024" viewBox="0 0 1024 1024">
  <!-- Intense Media Downloader (IMD) App Icon — Intense Softwares -->
  <rect x="32" y="32" width="960" height="960" rx="208" ry="208" fill="#111827" />
  <rect x="44" y="44" width="936" height="936" rx="196" ry="196" fill="none" stroke="#364E80" stroke-width="24" />

  <!-- Unified IMD Monogram (horizontally balanced, optically centered inside [134..890]):
       I = crisp vertical arrow shaft (#4F76FF) aligned to cap-height y=268
       M = geometric M with trimmed diagonal outer sides forming a sharp download arrowhead (#F5F7FC)
       D = bold geometric D matching cap-height y=268 and baseline y=756 (#F5F7FC) -->

  <!-- M with trimmed vertical shoulders descending into a sharp chevron arrowhead -->
  <polygon
    points="146,356 226,356 322,520 418,356 498,356 498,538 322,742 146,538"
    fill="#F5F7FC"
  />
  <!-- Inner negative-space cut defining the upper M valley cleanly around I -->
  <polygon
    points="226,356 418,356 322,520"
    fill="#111827"
  />
  <!-- Trim inner wings to emphasize crisp arrowhead chevron separation -->
  <polygon
    points="214,484 214,578 322,640 430,578 430,484 322,640"
    fill="none"
  />

  <!-- I vertical arrow shaft descending directly into the M valley as a fused download arrow -->
  <polygon
    points="282,258 362,258 362,566 322,626 282,566"
    fill="#4F76FF"
  />

  <!-- Trim-cut notches on lower outer shoulders of M so it reads cleanly as a winged M + arrowhead -->
  <polygon
    points="146,538 226,628 226,756 146,756"
    fill="#111827"
  />
  <polygon
    points="498,538 418,628 418,756 498,756"
    fill="#111827"
  />

  <!-- D balanced beside the I+M monogram, matching cap-height 258 and baseline 756 -->
  <path
    d="M 556 258 L 650 258 A 249 249 0 0 1 650 756 L 556 756 Z M 644 346 L 644 668 L 650 668 A 161 161 0 0 0 650 346 Z"
    fill="#F5F7FC"
    fill-rule="evenodd"
  />
</svg>
"""


def render_master(scale: int = 4) -> Image.Image:
    s = scale
    size = 1024 * s
    img = Image.new("RGBA", (size, size), (0, 0, 0, 0))
    draw = ImageDraw.Draw(img)

    # Rounded square tile & crisp bezel matching Photoshop-style app icon
    draw.rounded_rectangle([32 * s, 32 * s, 992 * s, 992 * s], radius=208 * s, fill=BG)
    draw.rounded_rectangle(
        [44 * s, 44 * s, 980 * s, 980 * s],
        radius=196 * s,
        outline=BORDER,
        width=24 * s,
    )

    # Geometric M silhouette with trimmed lower shoulders creating a sharp arrowhead
    draw.polygon(
        [
            (142 * s, 344 * s),
            (226 * s, 344 * s),
            (226 * s, 502 * s),
            (322 * s, 608 * s),
            (418 * s, 502 * s),
            (418 * s, 344 * s),
            (502 * s, 344 * s),
            (502 * s, 542 * s),
            (322 * s, 746 * s),
            (142 * s, 542 * s),
        ],
        fill=WHITE,
    )

    # I vertical download shaft descending cleanly into the M valley with sharp mitered tip
    draw.polygon(
        [
            (282 * s, 258 * s),
            (362 * s, 258 * s),
            (362 * s, 514 * s),
            (322 * s, 558 * s),
            (282 * s, 514 * s),
        ],
        fill=COBALT,
    )

    # Crisp D balanced beside the I+M monogram (top y=258, bottom y=756)
    draw.rectangle([558 * s, 258 * s, 650 * s, 756 * s], fill=WHITE)
    draw.pieslice([401 * s, 258 * s, 899 * s, 756 * s], start=270, end=90, fill=WHITE)
    # Inner counter of D
    draw.rectangle([644 * s, 346 * s, 652 * s, 668 * s], fill=BG)
    draw.pieslice([489 * s, 346 * s, 811 * s, 668 * s], start=270, end=90, fill=BG)

    return img.resize((1024, 1024), Image.Resampling.LANCZOS)


def main() -> None:
    PUBLIC.mkdir(parents=True, exist_ok=True)
    ASSETS.mkdir(parents=True, exist_ok=True)
    TAURI_ICONS.mkdir(parents=True, exist_ok=True)
    SCRATCH.mkdir(parents=True, exist_ok=True)

    # Keep SVG exactly synchronized with rendered geometry
    svg_exact = """<svg xmlns="http://www.w3.org/2000/svg" width="1024" height="1024" viewBox="0 0 1024 1024">
  <!-- Intense Media Downloader (IMD) Master Icon — Intense Softwares -->
  <rect x="32" y="32" width="960" height="960" rx="208" ry="208" fill="#111827" />
  <rect x="44" y="44" width="936" height="936" rx="196" ry="196" fill="none" stroke="#364E80" stroke-width="24" />
  <!-- M with trimmed vertical sides forming a crisp downward arrowhead -->
  <polygon points="142,344 226,344 226,502 322,608 418,502 418,344 502,344 502,542 322,746 142,542" fill="#F5F7FC" />
  <!-- I vertical shaft descending into the M arrowhead valley -->
  <polygon points="282,258 362,258 362,514 322,558 282,514" fill="#4F76FF" />
  <!-- D balanced beside the I+M monogram -->
  <path d="M 558 258 L 650 258 A 249 249 0 0 1 650 756 L 558 756 Z M 644 346 L 644 668 L 650 668 A 161 161 0 0 0 650 346 Z" fill="#F5F7FC" fill-rule="evenodd" />
</svg>
"""
    (PUBLIC / "imd-icon.svg").write_text(svg_exact, encoding="utf-8")
    (ASSETS / "imd-icon.svg").write_text(svg_exact, encoding="utf-8")

    master = render_master(scale=4)
    master.save(PUBLIC / "imd-icon-1024.png", "PNG", optimize=True)
    master.save(TAURI_ICONS / "icon.png", "PNG", optimize=True)
    master.resize((512, 512), Image.Resampling.LANCZOS).save(ASSETS / "imd-icon-512.png", "PNG", optimize=True)
    master.resize((256, 256), Image.Resampling.LANCZOS).save(TAURI_ICONS / "128x128@2x.png", "PNG", optimize=True)
    master.resize((128, 128), Image.Resampling.LANCZOS).save(TAURI_ICONS / "128x128.png", "PNG", optimize=True)
    master.resize((32, 32), Image.Resampling.LANCZOS).save(TAURI_ICONS / "32x32.png", "PNG", optimize=True)

    ico_sizes = [(16, 16), (24, 24), (32, 32), (48, 48), (64, 64), (128, 128), (256, 256)]
    master.save(TAURI_ICONS / "icon.ico", format="ICO", sizes=ico_sizes)
    master.save(PUBLIC / "favicon.ico", format="ICO", sizes=[(16, 16), (32, 32), (48, 48)])

    # Contact sheet across 512 down to 16px on dark & light backgrounds
    sheet = Image.new("RGBA", (1160, 520), (24, 28, 36, 255))
    sd = ImageDraw.Draw(sheet)
    sd.rectangle([0, 260, 1160, 520], fill=(242, 244, 248, 255))
    sizes = [200, 128, 64, 48, 32, 16]
    x = 36
    for sz in sizes:
        tile = master.resize((sz, sz), Image.Resampling.LANCZOS)
        sheet.alpha_composite(tile, (x, 30 + (200 - sz) // 2))
        sheet.alpha_composite(tile, (x, 290 + (200 - sz) // 2))
        x += sz + 44
    sheet.save(SCRATCH / "imd_icon_preview_v2.png", "PNG")
    print("Generated refined IMD v2 icons successfully.")


if __name__ == "__main__":
    main()
