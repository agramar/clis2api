"""Build the documentation site from the four READMEs.

Usage: python site/build.py [output directory, default: _site]
"""

import html
import re
import shutil
import sys
from pathlib import Path

import markdown
from markdown.extensions.toc import slugify_unicode

ROOT = Path(__file__).resolve().parent.parent
REPO = "https://github.com/agramar/clis2api"
SITE = "https://agramar.github.io/clis2api/"

# source, language tag, output directory, language name, contents label, skip link, warning label
PAGES = [
    ("README.md", "en", "", "English", "Contents", "Skip to content", "Warning"),
    ("README.ko.md", "ko", "ko/", "한국어", "목차", "본문으로 건너뛰기", "경고"),
    ("README.zh-CN.md", "zh-CN", "zh-cn/", "简体中文", "目录", "跳到正文", "警告"),
    ("README.ja.md", "ja", "ja/", "日本語", "目次", "本文へスキップ", "警告"),
]


def convert(text, warning):
    # The page header replaces the README's title, badges, language links and site link.
    lines = text.splitlines()
    end = next(i for i, line in enumerate(lines) if "README." in line and " | " in line)
    body = "\n".join(lines[end + 3 :])
    body = body.replace("> [!WARNING]\n> ", f"> **{warning}**\n>\n> ")

    def link(match):
        path = match[1]
        if not (ROOT / path).is_file():
            raise SystemExit(f"broken link in README: {path}")
        return f"]({REPO}/blob/main/{path})"

    body = re.sub(r"\]\((?!https?://|#)([^)]+)\)", link, body)
    converter = markdown.Markdown(
        extensions=["tables", "fenced_code", "toc", "sane_lists"],
        extension_configs={"toc": {"slugify": slugify_unicode, "toc_depth": "2-3"}},
    )
    content = converter.convert(body)
    content = content.replace("<table>", '<div class="table" tabindex="0"><table>')
    content = content.replace("</table>", "</table></div>")
    content = content.replace("<pre>", '<pre tabindex="0">')
    summary = re.search(r"<p>(.*?)</p>", content, re.S)[1]
    summary = html.escape(html.unescape(re.sub(r"<[^>]+>", "", summary)))
    return content, converter.toc, summary


def main():
    out = Path(sys.argv[1] if len(sys.argv) > 1 else ROOT / "_site")
    template = (ROOT / "site/template.html").read_text(encoding="utf-8")
    out.mkdir(parents=True, exist_ok=True)
    shutil.copy(ROOT / "site/style.css", out / "style.css")
    alternates = "\n".join(
        f'<link rel="alternate" hreflang="{tag}" href="{SITE}{path}">'
        for _, tag, path, *_ in PAGES
    )
    for source, lang, path, _, contents, skip, warning in PAGES:
        text = (ROOT / source).read_text(encoding="utf-8")
        content, toc, summary = convert(text, warning)
        base = "../" if path else "./"
        languages = "\n".join(
            f'<a href="{base}{other}" lang="{tag}" hreflang="{tag}"'
            f'{" aria-current=page" if tag == lang else ""}>{name}</a>'
            for _, tag, other, name, *_ in PAGES
        )
        values = {
            "lang": lang,
            "summary": summary,
            "canonical": SITE + path,
            "alternates": alternates,
            "base": base,
            "languages": languages,
            "contents": contents,
            "skip": skip,
            "repo": REPO,
            "toc": toc,
            "content": content,
        }
        page = re.sub(r"\{\{(\w+)\}\}", lambda match: values[match[1]], template)
        target = out / path / "index.html"
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_text(page, encoding="utf-8", newline="\n")
        print(target)


if __name__ == "__main__":
    main()
