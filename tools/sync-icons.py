"""Refresh the inline SVG so that the prototype still works as one offline file."""
from pathlib import Path

root = Path(__file__).resolve().parents[1]
prototype = root / "LuXoGit Design/Prototype/LuXoGit.html"
sprite = (root / "desktop/icons.svg").read_text(encoding="utf-8").strip()
html = prototype.read_text(encoding="utf-8")
begin = "<!-- Begin shared icons. Edit desktop/icons.svg and use tools/sync-icons.py. -->"
end = "<!-- End shared icons -->"
if html.count(begin) != 1 or html.count(end) != 1 or html.index(begin) >= html.index(end):
    raise SystemExit("Expected one shared icon block in LuXoGit.html")
updated = html[:html.index(begin) + len(begin)] + "\n" + sprite + "\n" + html[html.index(end):]
if updated != html:
    prototype.write_text(updated, encoding="utf-8")
