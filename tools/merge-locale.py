"""Git merge driver for the locale files: upstream's file with this fork's Hebrew lines put in.

Upstream edits the lines next to the Hebrew ones in every release, which an ordinary merge takes
for a conflict. Used by merge-upstream.sh: merge-locale.py <base> <ours> <theirs>, result in <ours>.
"""

import re
import sys


def read(path):
    with open(path, encoding="utf-8", newline="") as file:
        return file.read().replace("\r\n", "\n").split("\n")


def blocks(lines):
    """Yields (key, start, end) for each text; the lines before the first belong to none."""
    starts = [i for i, line in enumerate(lines) if re.match(r"[^\s#].*:\s*$", line)]
    for start, end in zip(starts, starts[1:] + [len(lines)]):
        yield lines[start].rstrip().rstrip(":"), start, end


def text(lines, lang):
    """The lines of one language in a block, its continuation lines included."""
    found = []
    for line in lines:
        if line.startswith(f"  {lang}:"):
            found = [line]
        elif found and line.startswith("   "):
            found.append(line)
        elif found:
            break
    return found


def names(lines):
    return sorted(re.findall(r"%\{\w+\}", "\n".join(lines)))


def main(ours_path, theirs_path):
    ours, theirs = read(ours_path), read(theirs_path)
    mine = {key: ours[start:end] for key, start, end in blocks(ours)}
    out, last = [], 0
    for key, start, end in blocks(theirs):
        block = theirs[start:end]
        old = mine.get(key, [])
        hebrew = text(old, "he")
        # A text that now fills in other values would show the wrong ones: English until it is
        # translated again.
        if hebrew and not text(block, "he") and names(text(old, "en")) == names(text(block, "en")):
            if text(old, "en") != text(block, "en"):
                print(f"English changed, check the Hebrew: {key}", file=sys.stderr)
            at = max(i for i, line in enumerate(block) if line.startswith("  ")) + 1
            block[at:at] = hebrew
        out += theirs[last:start] + block
        last = end
    out += theirs[last:]
    with open(ours_path, "w", encoding="utf-8", newline="\n") as file:
        file.write("\n".join(out))


main(sys.argv[2], sys.argv[3])
