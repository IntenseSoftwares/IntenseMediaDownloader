#!/usr/bin/env python3
"""Render the evergreen Microsoft Store 2:3 vertical poster for Intense Media Downloader.

Reads genuine Windows application screenshots from ../screenshots/ and the official
vector monogram from ../../../src/assets/imd-icon.svg. Outputs:
  ../imd-store-poster-2x3-1440x2160.png (1440 x 2160 px, exact 2:3 aspect ratio)

No version numbers, dates, release labels, or unsubstantiated claims appear in this asset.
"""

from __future__ import annotations

import base64
import io
import pathlib
from PIL import Image
from playwright.sync_api import sync_playwright

HERE = pathlib.Path(__file__).resolve().parent
OUT_DIR = HERE.parent
REPO_ROOT = OUT_DIR.parents[1]
SCREENSHOTS_DIR = OUT_DIR / "screenshots"
ICON_SVG_PATH = REPO_ROOT / "src" / "assets" / "imd-icon.svg"
OUTPUT_PNG = OUT_DIR / "imd-store-poster-2x3-1440x2160.png"

WIDTH = 1440
HEIGHT = 2160


def crop_to_data_uri(filename: str, box: tuple[int, int, int, int]) -> str:
    """Crop a genuine screenshot to exclude footer/version chrome and encode as PNG data URI."""
    im = Image.open(SCREENSHOTS_DIR / filename).convert("RGBA")
    cropped = im.crop(box)
    buf = io.BytesIO()
    cropped.save(buf, format="PNG", optimize=True)
    b64 = base64.b64encode(buf.getvalue()).decode("ascii")
    return f"data:image/png;base64,{b64}"


def load_icon_svg() -> str:
    raw = ICON_SVG_PATH.read_text(encoding="utf-8")
    return raw.replace(
        '<svg xmlns="http://www.w3.org/2000/svg" width="1024" height="1024" viewBox="0 0 1024 1024">',
        '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1024 1024" class="brand-icon" aria-label="Intense Media Downloader logo">',
    )


def build_html(icon_svg: str, shot_mv: str, shot_history: str, shot_converter: str) -> str:
    return f"""<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8" />
<style>
  * {{ box-sizing: border-box; margin: 0; padding: 0; }}
  html, body {{
    width: {WIDTH}px;
    height: {HEIGHT}px;
    overflow: hidden;
    font-family: 'Segoe UI Variable Display', 'Segoe UI Variable Text', 'Segoe UI', system-ui, sans-serif;
    background: #090d18;
    color: #f4f7fc;
    -webkit-font-smoothing: antialiased;
  }}

  .canvas {{
    position: relative;
    width: {WIDTH}px;
    height: {HEIGHT}px;
    overflow: hidden;
    background:
      radial-gradient(ellipse 90% 48% at 50% -6%, rgba(79, 118, 255, 0.34), transparent 62%),
      radial-gradient(ellipse 68% 40% at 14% 58%, rgba(56, 189, 248, 0.14), transparent 65%),
      radial-gradient(ellipse 72% 44% at 88% 72%, rgba(93, 120, 255, 0.18), transparent 64%),
      linear-gradient(175deg, #0b1020 0%, #0e1425 46%, #0a0e19 100%);
  }}

  /* Subtle precision architectural grid */
  .grid-bg {{
    position: absolute;
    inset: 0;
    background-image:
      linear-gradient(rgba(148, 163, 184, 0.055) 1px, transparent 1px),
      linear-gradient(90deg, rgba(148, 163, 184, 0.055) 1px, transparent 1px);
    background-size: 72px 72px;
    mask-image: radial-gradient(ellipse 88% 72% at 50% 34%, rgba(0,0,0,0.85), transparent 82%);
    -webkit-mask-image: radial-gradient(ellipse 88% 72% at 50% 34%, rgba(0,0,0,0.85), transparent 82%);
  }}

  /* Subtle light beam behind hero icon */
  .icon-halo {{
    position: absolute;
    top: 68px;
    left: 50%;
    transform: translateX(-50%);
    width: 360px;
    height: 360px;
    border-radius: 50%;
    background: radial-gradient(circle, rgba(79, 118, 255, 0.30) 0%, rgba(79, 118, 255, 0.06) 48%, transparent 72%);
    filter: blur(10px);
    pointer-events: none;
  }}

  .safe-frame {{
    position: relative;
    z-index: 2;
    width: 100%;
    height: 100%;
    padding: 112px 92px 96px 92px;
    display: flex;
    flex-direction: column;
    align-items: center;
  }}

  /* Top brand lockup */
  .brand-icon {{
    width: 152px;
    height: 152px;
    display: block;
    filter: drop-shadow(0 24px 48px rgba(3, 6, 18, 0.65));
  }}

  .eyebrow {{
    margin-top: 40px;
    display: inline-flex;
    align-items: center;
    gap: 12px;
    padding: 10px 24px;
    border-radius: 999px;
    background: rgba(255, 255, 255, 0.05);
    border: 1px solid rgba(133, 154, 255, 0.28);
    font-size: 20px;
    font-weight: 600;
    letter-spacing: 0.08em;
    text-transform: uppercase;
    color: #c9d6ff;
  }}

  .eyebrow-dot {{
    width: 8px;
    height: 8px;
    border-radius: 50%;
    background: #5b84ff;
    box-shadow: 0 0 12px rgba(91, 132, 255, 0.85);
  }}

  h1.title {{
    margin-top: 30px;
    text-align: center;
    font-size: 84px;
    font-weight: 700;
    line-height: 1.04;
    letter-spacing: -0.032em;
    color: #f8fafd;
  }}

  .title-line-accent {{
    display: block;
    background: linear-gradient(96deg, #a8bbff 0%, #6d92ff 50%, #7ad7ff 100%);
    -webkit-background-clip: text;
    background-clip: text;
    color: transparent;
  }}

  .subtitle {{
    margin-top: 28px;
    max-width: 980px;
    text-align: center;
    font-size: 30px;
    font-weight: 400;
    line-height: 1.42;
    color: #b7c3d8;
    letter-spacing: -0.008em;
  }}

  /* Layered authentic UI stage */
  .stage {{
    position: relative;
    width: 100%;
    height: 970px;
    margin-top: 48px;
  }}

  .stage-glow {{
    position: absolute;
    left: 50%;
    top: 44%;
    transform: translate(-50%, -50%);
    width: 1080px;
    height: 620px;
    border-radius: 50%;
    background: radial-gradient(ellipse, rgba(70, 97, 230, 0.24) 0%, rgba(56, 189, 248, 0.08) 46%, transparent 72%);
    pointer-events: none;
  }}

  .ui-frame {{
    position: absolute;
    overflow: hidden;
    border-radius: 18px;
    background: #13161c;
    border: 1px solid rgba(255, 255, 255, 0.16);
    box-shadow:
      0 42px 96px rgba(2, 6, 18, 0.72),
      0 12px 28px rgba(2, 6, 18, 0.45),
      inset 0 1px 0 rgba(255, 255, 255, 0.18);
  }}

  .ui-frame img {{
    display: block;
    width: 100%;
    height: auto;
  }}

  .frame-main {{
    width: 1180px;
    left: 50%;
    top: 12px;
    transform: translateX(-50%);
    z-index: 3;
    border-color: rgba(133, 154, 255, 0.34);
  }}

  .frame-back-left {{
    width: 710px;
    left: -12px;
    top: 600px;
    z-index: 4;
    transform: rotate(-1.3deg);
    border-color: rgba(255, 255, 255, 0.20);
  }}

  .frame-back-right {{
    width: 710px;
    right: -12px;
    top: 642px;
    z-index: 5;
    transform: rotate(1.1deg);
    border-color: rgba(133, 154, 255, 0.28);
  }}

  .frame-label {{
    display: flex;
    align-items: center;
    gap: 10px;
    height: 36px;
    padding: 0 16px;
    background: #191f2a;
    border-bottom: 1px solid rgba(255, 255, 255, 0.08);
    font-size: 14px;
    font-weight: 600;
    color: #c5d0e3;
    letter-spacing: 0.01em;
  }}

  .frame-label .dot {{
    width: 8px;
    height: 8px;
    border-radius: 50%;
    background: #4f76ff;
  }}
  .frame-label .dot.emerald {{ background: #3ac982; }}
  .frame-label .dot.sky {{ background: #59b8ff; }}

  /* Capability strip */
  .pills {{
    margin-top: 22px;
    display: flex;
    flex-wrap: wrap;
    justify-content: center;
    gap: 16px;
  }}

  .pill {{
    padding: 15px 28px;
    border-radius: 999px;
    background: rgba(28, 33, 45, 0.78);
    border: 1px solid rgba(255, 255, 255, 0.13);
    box-shadow: inset 0 1px 0 rgba(255, 255, 255, 0.09);
    font-size: 22px;
    font-weight: 600;
    color: #e6ecf7;
    letter-spacing: -0.005em;
  }}

  /* Bottom publisher anchor */
  .footer {{
    margin-top: auto;
    width: 100%;
    padding-top: 38px;
    border-top: 1px solid rgba(255, 255, 255, 0.10);
    display: flex;
    align-items: center;
    justify-content: space-between;
  }}

  .footer-left {{
    display: flex;
    flex-direction: column;
    gap: 6px;
  }}

  .footer-product {{
    font-size: 28px;
    font-weight: 700;
    color: #f4f7fc;
    letter-spacing: -0.02em;
  }}

  .footer-pub {{
    font-size: 20px;
    font-weight: 500;
    color: #8f9db6;
  }}

  .footer-right {{
    display: flex;
    align-items: center;
    gap: 14px;
    font-size: 19px;
    font-weight: 600;
    color: #a9b8d4;
    padding: 12px 24px;
    border-radius: 10px;
    background: rgba(255, 255, 255, 0.045);
    border: 1px solid rgba(255, 255, 255, 0.11);
  }}
</style>
</head>
<body>
  <div class="canvas">
    <div class="grid-bg"></div>
    <div class="icon-halo"></div>
    <div class="safe-frame">
      {icon_svg}

      <div class="eyebrow">
        <span class="eyebrow-dot"></span>
        <span>Windows Desktop App</span>
      </div>

      <h1 class="title">
        Intense Media
        <span class="title-line-accent">Downloader</span>
      </h1>

      <p class="subtitle">
        Download music, video, social posts, and direct links, then convert files locally on your PC.
      </p>

      <div class="stage">
        <div class="stage-glow"></div>

        <div class="ui-frame frame-main">
          <div class="frame-label">
            <span class="dot"></span>
            <span>Music &amp; Video — Direct Download &amp; Queue</span>
          </div>
          <img src="{shot_mv}" alt="Music and Video workspace" />
        </div>

        <div class="ui-frame frame-back-left">
          <div class="frame-label">
            <span class="dot emerald"></span>
            <span>Local Batch Converter</span>
          </div>
          <img src="{shot_converter}" alt="Converter workspace" />
        </div>

        <div class="ui-frame frame-back-right">
          <div class="frame-label">
            <span class="dot sky"></span>
            <span>Unified History &amp; Artwork</span>
          </div>
          <img src="{shot_history}" alt="Unified Downloads history" />
        </div>
      </div>

      <div class="pills">
        <span class="pill">Direct Audio</span>
        <span class="pill">Video Downloads</span>
        <span class="pill">Social &amp; HLS</span>
        <span class="pill">Local Converter</span>
        <span class="pill">No Ads</span>
      </div>

      <div class="footer">
        <div class="footer-left">
          <div class="footer-product">Intense Media Downloader</div>
          <div class="footer-pub">Published by Intense Softwares</div>
        </div>
        <div class="footer-right">
          <span>Desktop · Local-First · Open Source</span>
        </div>
      </div>
    </div>
  </div>
</body>
</html>
"""


def main() -> None:
    icon_svg = load_icon_svg()
    # Crop strictly above bottom footer bar (y=0..790 / 0..452 / 0..438) so zero version strings
    # and zero "lossless" / year labels appear anywhere in the poster.
    shot_mv = crop_to_data_uri("01-music-video-direct-audio.png", (0, 0, 1920, 790))
    shot_converter = crop_to_data_uri("07-converter.png", (228, 0, 1920, 452))
    shot_history = crop_to_data_uri("06-history-and-management.png", (228, 0, 1920, 442))

    html = build_html(icon_svg, shot_mv, shot_history, shot_converter)

    with sync_playwright() as p:
        browser = p.chromium.launch(headless=True)
        page = browser.new_page(viewport={"width": WIDTH, "height": HEIGHT}, device_scale_factor=1)
        page.set_content(html, wait_until="load")
        page.wait_for_timeout(200)
        page.screenshot(path=str(OUTPUT_PNG), full_page=False, type="png")
        browser.close()

    with Image.open(OUTPUT_PNG) as img:
        assert img.size == (WIDTH, HEIGHT), f"Expected {(WIDTH, HEIGHT)}, got {img.size}"
    print(f"Rendered {OUTPUT_PNG} ({WIDTH}x{HEIGHT}, {OUTPUT_PNG.stat().st_size:,} bytes)")


if __name__ == "__main__":
    main()
