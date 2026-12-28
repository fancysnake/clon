"""Overlap of clone pairs between the original Clone Digger and clon.

Two pairs match when they name the same two files and both sides share a line.
"""

import sys
import xml.etree.ElementTree as ET


def original_pairs(path, root):
    for dup in ET.parse(path).getroot().iter("duplication"):
        length = int(dup.get("lines"))
        yield tuple(
            (f.get("path").removeprefix(root), int(f.get("line")), int(f.get("line")) + length - 1)
            for f in dup.iter("file")
        )


def clon_pairs(path):
    for line in open(path):
        sides = []
        for location in line.split()[:2]:
            name, _, lines = location.rpartition(":")
            first, last = lines.split("-")
            sides.append((name.removeprefix("./"), int(first), int(last)))
        yield tuple(sides)


def overlap(x, y):
    return x[0] == y[0] and x[1] <= y[2] and y[1] <= x[2]


def matches(pair, others):
    a, b = pair
    return any(
        (overlap(a, c) and overlap(b, d)) or (overlap(a, d) and overlap(b, c)) for c, d in others
    )


def main(original_xml, clon_txt, root):
    original = list(original_pairs(original_xml, root))
    clon = list(clon_pairs(clon_txt))
    missed = [p for p in original if not matches(p, clon)]
    extra = [p for p in clon if not matches(p, original)]
    show = lambda p: " ".join(f"{name}:{first}-{last}" for name, first, last in p)
    print(f"original pairs: {len(original)}, found by clon: {len(original) - len(missed)}")
    print(f"clon pairs: {len(clon)}, found by original: {len(clon) - len(extra)}")
    print("\noriginal only:")
    print("\n".join(sorted(map(show, missed))))
    print("\nclon only:")
    print("\n".join(sorted(map(show, extra))))


main(*sys.argv[1:])
