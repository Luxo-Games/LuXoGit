"""Refresh the inline SVG so that the prototype still works as one offline file."""
import argparse
from pathlib import Path
from xml.etree import ElementTree

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("--check", action="store_true", help="Verify shared artwork without modifying it")
args = parser.parse_args()

root = Path(__file__).resolve().parents[1]
prototype = root / "LuXoGit Design/Prototype/LuXoGit.html"
if args.check:
    for asset in ["desktop/icons.svg", "LuXoGit Design/Figures/LuXoGit cup.svg"]:
        path = root / asset
        if not path.is_file() or path.is_symlink():
            raise SystemExit(f"Missing regular file in candidate: {asset}")
        try:
            svg = ElementTree.parse(path).getroot()
        except ElementTree.ParseError:
            raise SystemExit(f"Invalid SVG: {asset}") from None
        if svg.tag != "{http://www.w3.org/2000/svg}svg" or not len(svg):
            raise SystemExit(f"Expected non-empty SVG: {asset}")
    if not prototype.is_file() or prototype.is_symlink():
        raise SystemExit("Missing prototype for shared icon check")
sprite = (root / "desktop/icons.svg").read_text(encoding="utf-8").strip()
html = prototype.read_text(encoding="utf-8")
begin = "<!-- Begin shared icons. Edit desktop/icons.svg and use tools/sync-icons.py. -->"
end = "<!-- End shared icons -->"
if html.count(begin) != 1 or html.count(end) != 1 or html.index(begin) >= html.index(end):
    raise SystemExit("Expected one shared icon block in LuXoGit.html")
updated = html[:html.index(begin) + len(begin)] + "\n" + sprite + "\n" + html[html.index(end):]
if updated != html:
    if args.check:
        raise SystemExit("Prototype icons differ from desktop/icons.svg. Run tools/sync-icons.py.")
    prototype.write_text(updated, encoding="utf-8")
