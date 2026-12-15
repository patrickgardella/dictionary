"""Read the OED phonetics encoding and convert it to Unicode IPA."""

import re
from typing import NamedTuple

PHONETIC = re.compile(rb"<ph(?: [^>]*)?>([^<]*)</ph>")
PHONETIC_OPEN = re.compile(rb"<ph(?: [^>]*)?>")
HEADWORD_GROUP = re.compile(rb"<hg(?: [^>]*)?>(.*?)</hg>", re.DOTALL)
PRONUNCIATION_GROUP = re.compile(rb"<pr(?: [^>]*)?>(.*?)</pr>", re.DOTALL)
PRONUNCIATION_ITEMS = re.compile(
    PHONETIC.pattern + rb"|<la(?: [^>]*)?>(.*?)</la>", re.DOTALL
)
ELEMENT = re.compile(rb"<(/?)([a-z][a-z0-9]*)(?: [^>]*)?>")
CONTEXT_LABELS = {b"hg": b"ps", b"sub": b"bl", b"vfl": b"vf"}

# TNRPHON.TTF, Windows cmap 3/1, with the renderer's substitutions at
# 1000:9fa0. The IPA length mark covers both legacy length glyphs.
IPA = {char: char for char in "abcdefhijklmnoprstuvwxyz ()-/"}
IPA.update({
    '"': "ˈ", "%": "ˌ", "&": "æ", "3": "ɜ", "6": "ɐ", "9": "œ",
    ":": "ː", ";": "ː", "@": "ə", "A": "ɑ", "C": "ç", "D": "ð",
    "E": "ɛ", "F": "ʎ", "G": "ɤ", "H": "ɥ", "I": "ɪ", "J": "ɲ",
    "K": "ʁ", "N": "ŋ", "O": "ɔ", "Q": "ɒ", "S": "ʃ", "T": "θ",
    "U": "ʊ", "V": "ʌ", "X": "æ", "Y": "ʏ", "Z": "ʒ", "g": "ɡ", "{": "ø",
    "+": "", "~": "\u0303",
})


def to_ipa(code):
    """Return display IPA, then versions with the renderer's optional r on and off."""
    runs = []
    for part in code.split("R"):
        try:
            runs.append("".join(IPA[char] for char in part))
        except KeyError as error:
            raise ValueError(f"Unmapped pronunciation code U+{ord(error.args[0]):04X}") from error
    return "(r)".join(runs), "r".join(runs), "".join(runs)


def pronunciation_usage(markup, start=0, end=None):
    """Map form offsets to the preceding usage label in their pronunciation group."""
    if end is None:
        end = len(markup)
    for group in PRONUNCIATION_GROUP.finditer(markup, start, end):
        usage = b""
        for item in PRONUNCIATION_ITEMS.finditer(markup, *group.span(1)):
            if item[2] is not None:
                usage = item[2]
            else:
                yield item.start(), usage


def headword_pronunciation_usage(markup):
    """Map headword pronunciation sequence numbers to their source usage labels."""
    headword = HEADWORD_GROUP.search(markup)
    if headword is None:
        return {}
    usages = dict(pronunciation_usage(markup, *headword.span(1)))
    return {
        seq: usages[form.start()]
        for seq, form in enumerate(PHONETIC.finditer(markup, 0, headword.end(1)))
        if form.start() in usages
    }


class Element(NamedTuple):
    name: bytes
    start: int
    children: list[tuple[bytes, int, int]]


def contexts(markup):
    """Return structurally identified label markup by pronunciation offset."""
    stack = []
    labels = {}
    for token in ELEMENT.finditer(markup):
        closing, name = token.groups()
        if not closing:
            stack.append(Element(name, token.end(), []))
            continue
        for index in range(len(stack) - 1, -1, -1):
            if stack[index].name == name:
                break
        else:
            continue
        element = stack[index]
        del stack[index:]
        if stack and stack[-1].name in CONTEXT_LABELS:
            stack[-1].children.append((name, element.start, token.start()))
        expected = CONTEXT_LABELS.get(name)
        if expected is None:
            continue
        matching_labels = [(start, end) for kind, start, end in element.children if kind == expected]
        previous = None
        for child in element.children:
            kind, start, end = child
            if kind == b"pr":
                label = None
                if name == b"hg" and len(matching_labels) == 1:
                    label = matching_labels[0]
                elif name in (b"sub", b"vfl") and previous is not None and previous[0] == expected:
                    label = previous[1:]
                if label is not None:
                    for phonetic in PHONETIC.finditer(markup, start, end):
                        labels[phonetic.start()] = markup[label[0]:label[1]]
            previous = child
    return labels


def pronunciation_records(entry_id, markup, display_label):
    if b"<ph" not in markup:
        return
    elements = list(PHONETIC.finditer(markup))
    if len(elements) != sum(1 for _ in PHONETIC_OPEN.finditer(markup)):
        raise ValueError(f"Entry 0x{entry_id:08x}: unmatched or nested pronunciation markup")
    labels = contexts(markup)
    for seq, element in enumerate(elements):
        code = element[1].decode("ascii")
        try:
            ipa = to_ipa(code)
        except ValueError as error:
            raise ValueError(f"Entry 0x{entry_id:08x}, pronunciation {seq}: {error}") from error
        context = display_label(labels[element.start()]) if element.start() in labels else None
        yield entry_id, seq, code, *ipa, context
