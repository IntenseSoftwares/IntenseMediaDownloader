#!/usr/bin/env python3
"""Render evergreen, versionless promotional banners for Intense Media Downloader.

Generates 3 distinct campaign concepts, each separately art-directed in 3 aspect ratios:
  - 16:9 landscape (1920 x 1080 px)
  - 1:1 square     (1080 x 1080 px)
  - 9:16 vertical  (1080 x 1920 px)

Total: 9 final PNG files in store-assets/promo/.
Reads genuine app screenshots from ../../microsoft-store/screenshots/ (cropped to exclude
the bottom version footer and any date/restricted words) and the official logo from
../../../src/assets/imd-icon.svg.
"""

from __future__ import annotations

import base64
import io
import pathlib
from dataclasses import dataclass
from PIL import Image
from playwright.sync_api import sync_playwright

HERE = pathlib.Path(__file__).resolve().parent
OUT_DIR = HERE.parent
REPO_ROOT = OUT_DIR.parents[1]
SCREENSHOTS_DIR = OUT_DIR.parent / "microsoft-store" / "screenshots"
ICON_SVG_PATH = REPO_ROOT / "src" / "assets" / "imd-icon.svg"

FORMATS = [
    ("16x9", 1920, 1080),
    ("1x1", 1080, 1080),
    ("9x16", 1080, 1920),
]


def crop_to_data_uri(filename: str, box: tuple[int, int, int, int]) -> str:
    im = Image.open(SCREENSHOTS_DIR / filename).convert("RGBA")
    cropped = im.crop(box)
    buf = io.BytesIO()
    cropped.save(buf, format="PNG", optimize=True)
    b64 = base64.b64encode(buf.getvalue()).decode("ascii")
    return f"data:image/png;base64,{b64}"


def load_icon_svg(css_class: str = "logo-mark") -> str:
    raw = ICON_SVG_PATH.read_text(encoding="utf-8")
    return raw.replace(
        '<svg xmlns="http://www.w3.org/2000/svg" width="1024" height="1024" viewBox="0 0 1024 1024">',
        f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1024 1024" class="{css_class}" aria-label="Intense Media Downloader logo">',
    )


@dataclass(frozen=True)
class Concept:
    slug: str
    eyebrow: str
    headline_html: str
    subhead: str
    pills: list[str]
    primary_label: str
    primary_img_key: str
    secondary_label: str
    secondary_img_key: str
    # Color theme tokens
    bg_css: str
    accent_hex: str
    accent_soft_bg: str
    accent_border: str
    eyebrow_text: str
    headline_grad: str
    primary_dot: str
    secondary_dot: str
    motif_html: str
    footer_note: str


def build_concepts() -> list[Concept]:
    return [
        # Concept 1: All-in-One Media Hub (Intense Indigo)
        Concept(
            slug="all-in-one-media",
            eyebrow="Windows Desktop App",
            headline_html='One app for media<br><span class="hl-accent">and conversions.</span>',
            subhead="Download music, video, and direct links, then convert files locally with zero ads or accounts.",
            pills=["Music & Video", "Local Converter", "Direct & HLS"],
            primary_label="Music & Video Workspace",
            primary_img_key="mv_full",
            secondary_label="Local Batch Converter",
            secondary_img_key="converter",
            bg_css="""
                radial-gradient(ellipse 68% 62% at 82% 24%, rgba(79, 118, 255, 0.30), transparent 64%),
                radial-gradient(ellipse 56% 52% at 10% 92%, rgba(93, 120, 255, 0.20), transparent 64%),
                linear-gradient(140deg, #0b1020 0%, #101627 52%, #0a0f1c 100%)
            """,
            accent_hex="#5d84ff",
            accent_soft_bg="rgba(93, 120, 255, 0.14)",
            accent_border="rgba(133, 154, 255, 0.38)",
            eyebrow_text="#cad7ff",
            headline_grad="linear-gradient(96deg, #a8bbff 0%, #6d92ff 55%, #8ecbff 100%)",
            primary_dot="#4f76ff",
            secondary_dot="#3ac982",
            motif_html='<div class="motif-grid"></div>',
            footer_note="Intense Softwares · Windows Desktop",
        ),
        # Concept 2: Direct Source Audio & Flexible Video (Nocturnal Slate & Electric Sky)
        Concept(
            slug="audio-video-direct",
            eyebrow="Direct Source Audio & Video",
            headline_html='Your exact link.<br><span class="hl-accent">Full audio &amp; video.</span>',
            subhead="Keep original titles and artwork with Direct Download, or choose MP3 and 1080p MP4 outputs.",
            pills=["Source Title & Artwork", "MP3 Audio", "1080p MP4"],
            primary_label="Audio Mode — Direct Download",
            primary_img_key="mv_audio_top",
            secondary_label="Video Mode — 1080p MP4",
            secondary_img_key="mv_video_top",
            bg_css="""
                radial-gradient(ellipse 64% 58% at 18% 18%, rgba(56, 189, 248, 0.22), transparent 64%),
                radial-gradient(ellipse 68% 60% at 88% 82%, rgba(79, 118, 255, 0.26), transparent 62%),
                linear-gradient(150deg, #08111f 0%, #0e1729 52%, #0a101d 100%)
            """,
            accent_hex="#54c1ff",
            accent_soft_bg="rgba(56, 189, 248, 0.12)",
            accent_border="rgba(106, 200, 255, 0.38)",
            eyebrow_text="#bae6fd",
            headline_grad="linear-gradient(96deg, #7dd3fc 0%, #60a5fa 55%, #a5b4fc 100%)",
            primary_dot="#54c1ff",
            secondary_dot="#818cf8",
            motif_html="""
                <div class="motif-rings"></div>
                <div class="motif-bars" aria-hidden="true">
                  <span style="height:28%"></span><span style="height:56%"></span><span style="height:38%"></span>
                  <span style="height:82%"></span><span style="height:64%"></span><span style="height:46%"></span>
                  <span style="height:94%"></span><span style="height:52%"></span><span style="height:70%"></span>
                  <span style="height:34%"></span><span style="height:60%"></span><span style="height:40%"></span>
                  <span style="height:78%"></span><span style="height:48%"></span><span style="height:26%"></span>
                </div>
            """,
            footer_note="Intense Softwares · Audio & Video Workflow",
        ),
        # Concept 3: Social Posts, Direct Links & HLS Streams (Emerald Botanical Dark)
        Concept(
            slug="social-universal-workflow",
            eyebrow="Social, Direct Links & HLS",
            headline_html='Social posts,<br><span class="hl-accent">links &amp; HLS streams.</span>',
            subhead="Save public Instagram, Threads, and Facebook posts alongside HTTP transfers and local conversion.",
            pills=["Instagram · Threads · Facebook", "HTTP & HLS", "Local Files"],
            primary_label="Social Media Queue",
            primary_img_key="social",
            secondary_label="Universal Downloader",
            secondary_img_key="universal_top",
            bg_css="""
                radial-gradient(ellipse 64% 58% at 78% 18%, rgba(58, 201, 130, 0.22), transparent 64%),
                radial-gradient(ellipse 58% 55% at 14% 86%, rgba(21, 122, 73, 0.24), transparent 64%),
                linear-gradient(145deg, #0b1412 0%, #101b18 52%, #0a1210 100%)
            """,
            accent_hex="#3ac982",
            accent_soft_bg="rgba(58, 201, 130, 0.13)",
            accent_border="rgba(58, 201, 130, 0.36)",
            eyebrow_text="#b8f5d6",
            headline_grad="linear-gradient(96deg, #6ee7b7 0%, #34d399 55%, #7dd3fc 100%)",
            primary_dot="#3ac982",
            secondary_dot="#4f76ff",
            motif_html='<div class="motif-dots"></div>',
            footer_note="Intense Softwares · Public Media & Direct Links",
        ),
    ]


def common_css(c: Concept, w: int, h: int) -> str:
    return f"""
  * {{ box-sizing: border-box; margin: 0; padding: 0; }}
  html, body {{
    width: {w}px;
    height: {h}px;
    overflow: hidden;
    font-family: 'Segoe UI Variable Display', 'Segoe UI Variable Text', 'Segoe UI', system-ui, sans-serif;
    color: #f4f7fc;
    background: #0a0f1c;
    -webkit-font-smoothing: antialiased;
  }}

  .canvas {{
    position: relative;
    width: {w}px;
    height: {h}px;
    overflow: hidden;
    background: {c.bg_css};
  }}

  .motif-grid {{
    position: absolute;
    inset: 0;
    background-image:
      linear-gradient(rgba(148, 163, 184, 0.055) 1px, transparent 1px),
      linear-gradient(90deg, rgba(148, 163, 184, 0.055) 1px, transparent 1px);
    background-size: 64px 64px;
    mask-image: radial-gradient(ellipse 90% 80% at 62% 38%, rgba(0,0,0,0.85), transparent 82%);
    -webkit-mask-image: radial-gradient(ellipse 90% 80% at 62% 38%, rgba(0,0,0,0.85), transparent 82%);
    pointer-events: none;
  }}

  .motif-rings {{
    position: absolute;
    width: 1100px;
    height: 1100px;
    border-radius: 50%;
    border: 1px solid rgba(96, 165, 250, 0.11);
    box-shadow:
      inset 0 0 0 90px rgba(96, 165, 250, 0.015),
      0 0 0 110px rgba(56, 189, 248, 0.045);
    pointer-events: none;
  }}

  .motif-bars {{
    position: absolute;
    display: flex;
    align-items: flex-end;
    gap: 10px;
    height: 110px;
    opacity: 0.22;
    pointer-events: none;
  }}
  .motif-bars span {{
    display: block;
    width: 7px;
    border-radius: 999px;
    background: linear-gradient(180deg, #7dd3fc 0%, #4f76ff 100%);
  }}

  .motif-dots {{
    position: absolute;
    inset: 0;
    background-image: radial-gradient(rgba(58, 201, 130, 0.13) 1.5px, transparent 1.5px);
    background-size: 40px 40px;
    mask-image: radial-gradient(ellipse 84% 78% at 72% 34%, rgba(0,0,0,0.85), transparent 80%);
    -webkit-mask-image: radial-gradient(ellipse 84% 78% at 72% 34%, rgba(0,0,0,0.85), transparent 80%);
    pointer-events: none;
  }}

  .logo-row {{
    display: flex;
    align-items: center;
    gap: 18px;
  }}
  .logo-mark {{
    width: 64px;
    height: 64px;
    flex-shrink: 0;
    filter: drop-shadow(0 12px 26px rgba(0, 0, 0, 0.45));
  }}
  .brand-wordmark {{
    font-size: 24px;
    font-weight: 700;
    letter-spacing: -0.02em;
    color: #f3f6fb;
    line-height: 1.15;
  }}
  .brand-sub {{
    font-size: 16px;
    font-weight: 500;
    color: #96a4bd;
    margin-top: 2px;
  }}

  .eyebrow {{
    display: inline-flex;
    align-items: center;
    gap: 10px;
    padding: 8px 18px;
    border-radius: 999px;
    background: {c.accent_soft_bg};
    border: 1px solid {c.accent_border};
    font-size: 15px;
    font-weight: 700;
    letter-spacing: 0.08em;
    text-transform: uppercase;
    color: {c.eyebrow_text};
    width: fit-content;
  }}
  .eyebrow-dot {{
    width: 8px;
    height: 8px;
    border-radius: 50%;
    background: {c.accent_hex};
  }}

  h1 {{
    font-weight: 700;
    line-height: 1.04;
    letter-spacing: -0.032em;
    color: #f8fafd;
  }}
  .hl-accent {{
    background: {c.headline_grad};
    -webkit-background-clip: text;
    background-clip: text;
    color: transparent;
  }}

  .subhead {{
    font-weight: 400;
    line-height: 1.45;
    color: #bac6da;
    letter-spacing: -0.005em;
  }}

  .pills {{
    display: flex;
    flex-wrap: wrap;
    gap: 12px;
  }}
  .pill {{
    padding: 10px 20px;
    border-radius: 999px;
    background: rgba(24, 30, 42, 0.78);
    border: 1px solid rgba(255, 255, 255, 0.14);
    font-size: 17px;
    font-weight: 600;
    color: #e7eef9;
  }}

  .ui-card {{
    position: absolute;
    overflow: hidden;
    border-radius: 16px;
    background: #13161c;
    border: 1px solid rgba(255, 255, 255, 0.18);
    box-shadow:
      0 36px 86px rgba(2, 6, 18, 0.68),
      0 10px 24px rgba(2, 6, 18, 0.44),
      inset 0 1px 0 rgba(255, 255, 255, 0.16);
  }}
  .ui-card.primary {{
    border-color: {c.accent_border};
  }}
  .ui-card img {{
    display: block;
    width: 100%;
    height: auto;
  }}
  .card-bar {{
    display: flex;
    align-items: center;
    gap: 9px;
    height: 32px;
    padding: 0 14px;
    background: #191f2a;
    border-bottom: 1px solid rgba(255, 255, 255, 0.08);
    font-size: 13px;
    font-weight: 600;
    color: #cad4e6;
    letter-spacing: 0.01em;
  }}
  .card-bar .dot {{
    width: 8px;
    height: 8px;
    border-radius: 50%;
  }}
  .card-bar .dot.p {{ background: {c.primary_dot}; }}
  .card-bar .dot.s {{ background: {c.secondary_dot}; }}

  .footer-note {{
    font-size: 17px;
    font-weight: 500;
    color: #8f9db6;
  }}
"""


def build_layout_16x9(c: Concept, icon_svg: str, imgs: dict[str, str]) -> str:
    pills_html = "".join(f'<span class="pill">{p}</span>' for p in c.pills)
    extra_css = f"""
      .motif-rings {{ right: -260px; top: -180px; }}
      .motif-bars {{ left: 90px; bottom: 132px; }}

      .copy-col {{
        position: relative;
        z-index: 4;
        width: 780px;
        height: 100%;
        padding: 84px 0 84px 92px;
        display: flex;
        flex-direction: column;
      }}
      .copy-body {{
        margin-top: auto;
        margin-bottom: auto;
      }}
      h1 {{
        margin-top: 26px;
        font-size: 74px;
      }}
      .subhead {{
        margin-top: 24px;
        font-size: 26px;
        max-width: 660px;
      }}
      .pills {{
        margin-top: 34px;
      }}
      .footer-note {{
        padding-top: 20px;
        border-top: 1px solid rgba(255, 255, 255, 0.10);
        max-width: 580px;
      }}

      .visual-col {{
        position: absolute;
        right: 0;
        top: 0;
        width: 1120px;
        height: 1080px;
        z-index: 2;
      }}
      .ui-card.primary {{
        width: 1010px;
        left: 72px;
        top: 128px;
        z-index: 3;
      }}
      .ui-card.secondary {{
        width: 820px;
        left: 14px;
        top: 590px;
        z-index: 4;
        transform: rotate(-1.2deg);
      }}
    """
    if c.slug == "audio-video-direct":
        extra_css += """
          .ui-card.primary { width: 990px; left: 60px; top: 208px; }
          .ui-card.secondary { width: 940px; left: 108px; top: 534px; transform: rotate(0.9deg); }
        """
    elif c.slug == "social-universal-workflow":
        extra_css += """
          .ui-card.primary { width: 980px; left: 74px; top: 186px; }
          .ui-card.secondary { width: 940px; left: 26px; top: 566px; transform: rotate(-1.0deg); }
        """

    return f"""<!DOCTYPE html>
<html lang="en">
<head><meta charset="utf-8" /><style>{common_css(c, 1920, 1080)}{extra_css}</style></head>
<body>
  <div class="canvas">
    {c.motif_html}
    <div class="copy-col">
      <div class="logo-row">
        {icon_svg}
        <div>
          <div class="brand-wordmark">Intense Media Downloader</div>
          <div class="brand-sub">Intense Softwares</div>
        </div>
      </div>

      <div class="copy-body">
        <div class="eyebrow"><span class="eyebrow-dot"></span><span>{c.eyebrow}</span></div>
        <h1>{c.headline_html}</h1>
        <p class="subhead">{c.subhead}</p>
        <div class="pills">{pills_html}</div>
      </div>

      <div class="footer-note">{c.footer_note}</div>
    </div>

    <div class="visual-col">
      <div class="ui-card primary">
        <div class="card-bar"><span class="dot p"></span><span>{c.primary_label}</span></div>
        <img src="{imgs[c.primary_img_key]}" alt="{c.primary_label}" />
      </div>
      <div class="ui-card secondary">
        <div class="card-bar"><span class="dot s"></span><span>{c.secondary_label}</span></div>
        <img src="{imgs[c.secondary_img_key]}" alt="{c.secondary_label}" />
      </div>
    </div>
  </div>
</body>
</html>
"""


def build_layout_1x1(c: Concept, icon_svg: str, imgs: dict[str, str]) -> str:
    pills_html = "".join(f'<span class="pill">{p}</span>' for p in c.pills)
    extra_css = f"""
      .motif-rings {{ left: 50%; top: 180px; transform: translateX(-50%); width: 880px; height: 880px; }}
      .motif-bars {{ right: 72px; bottom: 26px; height: 50px; gap: 6px; opacity: 0.24; z-index: 5; }}
      .motif-bars span {{ width: 5px; }}

      .top {{
        position: relative;
        z-index: 4;
        padding: 64px 72px 0 72px;
      }}
      .logo-row {{ justify-content: space-between; width: 100%; }}
      .logo-left {{ display: flex; align-items: center; gap: 16px; }}
      .logo-mark {{ width: 56px; height: 56px; }}
      .brand-wordmark {{ font-size: 22px; }}
      .brand-sub {{ font-size: 15px; }}

      h1 {{
        margin-top: 32px;
        font-size: 62px;
      }}
      .subhead {{
        margin-top: 16px;
        font-size: 22px;
        max-width: 860px;
      }}
      .pills {{ margin-top: 22px; gap: 10px; }}
      .pill {{ font-size: 15px; padding: 8px 16px; }}

      .stage {{
        position: relative;
        width: 100%;
        height: 600px;
        margin-top: 22px;
        z-index: 3;
      }}
      .ui-card.primary {{
        width: 850px;
        left: 68px;
        top: 8px;
        z-index: 3;
      }}
      .ui-card.secondary {{
        width: 690px;
        right: 48px;
        top: 332px;
        z-index: 4;
        transform: rotate(1.1deg);
      }}
      .bottom-strip {{
        position: absolute;
        left: 72px;
        right: 72px;
        bottom: 32px;
        z-index: 5;
        display: flex;
        align-items: center;
        justify-content: space-between;
      }}
      .footer-note {{
        font-size: 15px;
        padding: 8px 16px;
        border-radius: 999px;
        background: rgba(11, 16, 32, 0.80);
        border: 1px solid rgba(255, 255, 255, 0.10);
      }}
    """
    if c.slug == "audio-video-direct":
        extra_css += """
          .ui-card.primary { width: 890px; left: 66px; top: 34px; }
          .ui-card.secondary { width: 830px; right: 56px; top: 280px; transform: rotate(-0.8deg); }
        """
    elif c.slug == "social-universal-workflow":
        extra_css += """
          .ui-card.primary { width: 870px; left: 64px; top: 24px; }
          .ui-card.secondary { width: 800px; right: 56px; top: 318px; transform: rotate(0.9deg); }
        """

    return f"""<!DOCTYPE html>
<html lang="en">
<head><meta charset="utf-8" /><style>{common_css(c, 1080, 1080)}{extra_css}</style></head>
<body>
  <div class="canvas">
    {c.motif_html}
    <div class="top">
      <div class="logo-row">
        <div class="logo-left">
          {icon_svg}
          <div>
            <div class="brand-wordmark">Intense Media Downloader</div>
            <div class="brand-sub">Intense Softwares</div>
          </div>
        </div>
        <div class="eyebrow"><span class="eyebrow-dot"></span><span>{c.eyebrow}</span></div>
      </div>

      <h1>{c.headline_html}</h1>
      <p class="subhead">{c.subhead}</p>
      <div class="pills">{pills_html}</div>
    </div>

    <div class="stage">
      <div class="ui-card primary">
        <div class="card-bar"><span class="dot p"></span><span>{c.primary_label}</span></div>
        <img src="{imgs[c.primary_img_key]}" alt="{c.primary_label}" />
      </div>
      <div class="ui-card secondary">
        <div class="card-bar"><span class="dot s"></span><span>{c.secondary_label}</span></div>
        <img src="{imgs[c.secondary_img_key]}" alt="{c.secondary_label}" />
      </div>
    </div>

    <div class="bottom-strip">
      <div class="footer-note">{c.footer_note}</div>
    </div>
  </div>
</body>
</html>
"""


def build_layout_9x16(c: Concept, icon_svg: str, imgs: dict[str, str]) -> str:
    pills_html = "".join(f'<span class="pill">{p}</span>' for p in c.pills)
    extra_css = f"""
      .motif-rings {{ left: 50%; top: 80px; transform: translateX(-50%); width: 920px; height: 920px; }}
      .motif-bars {{ left: 50%; bottom: 256px; transform: translateX(-50%); height: 84px; opacity: 0.20; }}

      .wrap {{
        position: relative;
        z-index: 3;
        width: 100%;
        height: 100%;
        padding: 136px 76px 136px 76px;
        display: flex;
        flex-direction: column;
        align-items: center;
        text-align: center;
      }}
      .logo-mark {{ width: 120px; height: 120px; }}
      .eyebrow {{ margin-top: 34px; font-size: 16px; padding: 10px 22px; }}
      h1 {{
        margin-top: 30px;
        font-size: 74px;
        line-height: 1.05;
      }}
      .subhead {{
        margin-top: 26px;
        font-size: 28px;
        max-width: 860px;
      }}

      .stage {{
        position: relative;
        width: 100%;
        height: 760px;
        margin-top: 56px;
      }}
      .ui-card.primary {{
        width: 928px;
        left: 0;
        top: 24px;
        z-index: 3;
      }}
      .ui-card.secondary {{
        width: 900px;
        left: 14px;
        top: 430px;
        z-index: 4;
        transform: rotate(-1.0deg);
      }}

      .pills {{
        margin-top: 24px;
        justify-content: center;
        gap: 12px;
      }}
      .pill {{
        font-size: 19px;
        padding: 12px 22px;
      }}

      .footer {{
        margin-top: auto;
        width: 100%;
        padding-top: 28px;
        border-top: 1px solid rgba(255, 255, 255, 0.12);
        display: flex;
        flex-direction: column;
        align-items: center;
        gap: 6px;
      }}
      .footer-brand {{
        font-size: 26px;
        font-weight: 700;
        color: #f4f7fc;
        letter-spacing: -0.02em;
      }}
      .footer-note {{
        font-size: 19px;
      }}
    """
    if c.slug == "audio-video-direct":
        extra_css += """
          .ui-card.primary { width: 928px; left: 0; top: 64px; }
          .ui-card.secondary { width: 916px; left: 6px; top: 378px; transform: rotate(0.9deg); }
        """
    elif c.slug == "social-universal-workflow":
        extra_css += """
          .ui-card.primary { width: 928px; left: 0; top: 44px; }
          .ui-card.secondary { width: 916px; left: 6px; top: 416px; transform: rotate(-0.9deg); }
        """

    return f"""<!DOCTYPE html>
<html lang="en">
<head><meta charset="utf-8" /><style>{common_css(c, 1080, 1920)}{extra_css}</style></head>
<body>
  <div class="canvas">
    {c.motif_html}
    <div class="wrap">
      {icon_svg}
      <div class="eyebrow"><span class="eyebrow-dot"></span><span>{c.eyebrow}</span></div>
      <h1>{c.headline_html}</h1>
      <p class="subhead">{c.subhead}</p>

      <div class="stage">
        <div class="ui-card primary">
          <div class="card-bar"><span class="dot p"></span><span>{c.primary_label}</span></div>
          <img src="{imgs[c.primary_img_key]}" alt="{c.primary_label}" />
        </div>
        <div class="ui-card secondary">
          <div class="card-bar"><span class="dot s"></span><span>{c.secondary_label}</span></div>
          <img src="{imgs[c.secondary_img_key]}" alt="{c.secondary_label}" />
        </div>
      </div>

      <div class="pills">{pills_html}</div>

      <div class="footer">
        <div class="footer-brand">Intense Media Downloader</div>
        <div class="footer-note">{c.footer_note}</div>
      </div>
    </div>
  </div>
</body>
</html>
"""


def main() -> None:
    icon_svg = load_icon_svg()
    # Every crop excludes the bottom v6.0.0 footer, any year strings ("2026"), and "lossless" text.
    imgs = {
        "mv_full": crop_to_data_uri("01-music-video-direct-audio.png", (0, 0, 1920, 790)),
        "mv_audio_top": crop_to_data_uri("01-music-video-direct-audio.png", (228, 0, 1920, 396)),
        "mv_video_top": crop_to_data_uri("03-video-downloads.png", (228, 0, 1920, 396)),
        "social": crop_to_data_uri("04-social-media.png", (228, 0, 1920, 512)),
        "universal_top": crop_to_data_uri("05-universal-downloader.png", (228, 0, 1920, 368)),
        "converter": crop_to_data_uri("07-converter.png", (228, 0, 1920, 452)),
    }

    concepts = build_concepts()
    builders = {
        "16x9": build_layout_16x9,
        "1x1": build_layout_1x1,
        "9x16": build_layout_9x16,
    }

    with sync_playwright() as p:
        browser = p.chromium.launch(headless=True)
        for c in concepts:
            for ratio, width, height in FORMATS:
                out_path = OUT_DIR / f"{c.slug}-{ratio}-{width}x{height}.png"
                html = builders[ratio](c, icon_svg, imgs)
                page = browser.new_page(viewport={"width": width, "height": height}, device_scale_factor=1)
                page.set_content(html, wait_until="load")
                page.wait_for_timeout(180)
                page.screenshot(path=str(out_path), full_page=False, type="png")
                page.close()
                with Image.open(out_path) as check:
                    assert check.size == (width, height), f"{out_path}: expected {(width, height)}, got {check.size}"
                print(f"Rendered {out_path.name} ({width}x{height}, {out_path.stat().st_size:,} bytes)")
        browser.close()


if __name__ == "__main__":
    main()
