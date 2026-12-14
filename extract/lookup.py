#!/usr/bin/env python3
"""Look up headwords in the local OED SQLite database."""

import argparse
import os
import re
import sqlite3
import sys
from contextlib import closing
from pathlib import Path
from typing import NamedTuple
from unicodedata import normalize

from build_db import BUILD_DIR, HEADWORD_ENTITIES, fold_search_key
from pronunciations import PHONETIC, contexts, to_ipa

DEFAULT_DATABASE = BUILD_DIR / "sqlite" / "oed.db"
ENTITY = re.compile(r"&([^&<>.\s]+)\.")
TAG = re.compile(r"<[^>]+>")
STRESS_MARK = re.compile(r"&smm?\.")
SPELLING = re.compile(r"<(hw|bl|vf)(?:\s[^>]*)?>(.*?)</\1>", re.DOTALL)
HOMOGRAPH = re.compile(r"<hm>.*?</hm>", re.DOTALL)
NON_DEFINITION = re.compile(
    r"<(hg|etym|vfl|qp|q|pr|ph)(?:\s[^>]*)?>.*?</\1>", re.DOTALL
)
HEADER_PERIOD = re.compile(r"\A(<(?:e|ve)(?:\s[^>]*)?>)\s*\.(?=\s|<|$)")
SENSE = re.compile(r"<(/?)(s\d[a-z]*)(?:\s([^>]*))?>")
SENSE_NUMBER = re.compile(r"(?:^|\s)num=([^\s>]+)")
VARIANT_ENTRY = re.compile(r"<ve(?:\s[^>]*)?>")
BOLD_OPEN = re.compile(r"<bl(?:\s[^>]*)?>")
SUBENTRY = re.compile(r"<(/?)sub(?:\s[^>]*)?>")
PASSAGE_BREAK = re.compile(r"</?(?:bl|sub|s[0-7][a-z]*|sg|sn|db|cb|q|qp|e|ve)(?:\s[^>]*)?>")
TEXT_ENTITIES = HEADWORD_ENTITIES | {"and": "and", "or": "or", "cq": "’", "es": " "}


class Entry(NamedTuple):
    entry_id: int
    headword: str
    markup: str


class Match(NamedTuple):
    row: int
    spelling: str
    entry: Entry
    locator: int
    is_variant: bool


class Reference(NamedTuple):
    headword: str
    grammar: str
    homograph: str


class Passage(NamedTuple):
    markup: str
    label_offset: int


def lookup(db, query):
    """Yield entry-start matches first, then matches inside other entries."""
    display = normalize("NFC", query.strip())
    wildcards = "*" in display or "?" in display
    key = fold_search_key(display, wildcards=wildcards)
    if not key:
        raise ValueError("Enter a headword or wildcard pattern")
    operator = "GLOB" if wildcards else "="
    for row, spelling, entry_id, locator, is_variant in db.execute(f"""
        SELECT row, display, entry_id, locator, is_variant FROM headwords
        WHERE key {operator} ?
        ORDER BY is_variant, (display = ?) DESC, row
    """, (key, display)):
        entry = db.execute(
            "SELECT entry_id, headword, markup FROM entries WHERE entry_id = ?", (entry_id,)
        ).fetchone()
        if entry is None:
            raise ValueError(f"Word List row {row} refers to a missing entry")
        yield Match(row, spelling, Entry(*entry), locator, bool(is_variant))


def element(markup, name):
    match = re.search(fr"<{name}(?:\s[^>]*)?>(.*?)</{name}>", markup, re.DOTALL)
    return match[1] if match else ""


def plain_text(markup, *, keep_stress=False):
    if not keep_stress:
        markup = STRESS_MARK.sub("", markup)
    text = TAG.sub("", markup)
    text = ENTITY.sub(lambda match: TEXT_ENTITIES.get(match[1], match[0]), text)
    text = "".join(char for char in text if char.isprintable() or char.isspace())
    return normalize("NFC", " ".join(text.split()))


def visible_spelling(entry, stored):
    if "'" not in stored and '"' not in stored:
        return stored
    displays = set()
    for form in SPELLING.finditer(entry.markup):
        markup = HOMOGRAPH.sub("", form[2])
        if plain_text(markup, keep_stress=True) == stored:
            displays.add(plain_text(markup))
    return next(iter(displays)) if len(displays) == 1 else stored


def qualifiers(markup):
    grammar = element(markup, "ps")
    number = plain_text(element(grammar, "hm") or element(markup, "hm"))
    pos = plain_text(HOMOGRAPH.sub("", grammar))
    return pos, number


def entry_title(entry, headword):
    grammar, number = qualifiers(element(entry.markup, "hg"))
    qualifier = " ".join(part for part in (grammar, number) if part)
    return f"{headword}, {qualifier}" if qualifier else headword


def cross_reference(entry):
    if not VARIANT_ENTRY.match(entry.markup):
        return None
    references = re.findall(r"<xr(?:\s[^>]*)?>(.*?)</xr>", entry.markup, re.DOTALL)
    if len(references) != 1:
        return None
    markup = references[0]
    headword = plain_text(element(markup, "x"))
    return Reference(headword, *qualifiers(markup)) if headword else None


def resolve_reference(db, reference):
    try:
        key = fold_search_key(reference.headword)
    except ValueError:
        return None
    if not key:
        return None
    candidates = []
    for values in db.execute("""
        SELECT DISTINCT e.entry_id, e.headword, e.markup
        FROM headwords AS h JOIN entries AS e USING (entry_id)
        WHERE h.key = ? AND h.is_variant = 0
    """, (key,)):
        entry = Entry(*values)
        grammar, number = qualifiers(element(entry.markup, "hg"))
        if reference.grammar and grammar != reference.grammar:
            continue
        if reference.homograph and number != reference.homograph:
            continue
        candidates.append(entry)
    exact = [entry for entry in candidates
             if entry.headword.casefold() == reference.headword.casefold()]
    if exact:
        candidates = exact
    return candidates[0] if len(candidates) == 1 else None


def definition_lines(entry):
    # Sense nodes carry definition text directly. Quotations and etymology
    # have their own blocks, which can be omitted before reading the senses.
    body = NON_DEFINITION.sub(" ", entry.markup)
    body = HEADER_PERIOD.sub(r"\1", body)
    if VARIANT_ENTRY.match(body):
        note = plain_text(body)
        if note and note != ".":
            yield note
        return

    scope = []
    previous = 0
    for tag in SENSE.finditer(body):
        text = plain_text(body[previous:tag.start()])
        if text and text != ".":
            labels = " ".join(label + "." for _, label in scope if label)
            yield f"{labels} {text}" if labels else text
        closing_tag, name, attributes = tag.groups()
        if closing_tag:
            for index in range(len(scope) - 1, -1, -1):
                if scope[index][0] == name:
                    del scope[index:]
                    break
        else:
            match = SENSE_NUMBER.search(attributes or "")
            scope.append((name, match[1].strip("'\"") if match else ""))
        previous = tag.end()
    trailing = plain_text(body[previous:])
    if trailing and trailing != ".":
        yield trailing


def passage_at(markup, record_start, record_end):
    """Select the tagged passage whose bold label starts in a CD record."""
    label = BOLD_OPEN.search(markup, record_start)
    if label is None or label.start() >= record_end:
        return None
    next_label = BOLD_OPEN.search(markup, label.end())
    if next_label and next_label.start() < record_end:
        return None

    open_subentries = []
    for tag in SUBENTRY.finditer(markup, 0, label.start()):
        if not tag[1]:
            open_subentries.append(tag.start())
        elif open_subentries:
            open_subentries.pop()
    if open_subentries:
        start = open_subentries[-1]
        depth = 1
        for tag in SUBENTRY.finditer(markup, label.end()):
            depth += -1 if tag[1] else 1
            if depth == 0:
                return Passage(markup[start:tag.end()], label.start() - start)
        return None

    # A few bold forms are unwrapped. Limit their excerpt to the next
    # labelled form or paragraph boundary instead of taking the parent entry.
    label_end = markup.find("</bl>", label.end())
    if label_end == -1 or (next_label and next_label.start() < label_end):
        return None
    label_end += len("</bl>")
    boundary = PASSAGE_BREAK.search(markup, label_end)
    return Passage(markup[label.start():boundary.start()], 0) if boundary else None


def targeted_pronunciations(passage):
    markup = passage.markup.encode("ascii")
    labels = contexts(markup)
    target = element(passage.markup[passage.label_offset:], "bl").encode("ascii")
    next_label = BOLD_OPEN.search(passage.markup, passage.label_offset + 1)
    stop = next_label.start() if next_label else len(markup)
    for pronunciation in PHONETIC.finditer(markup, passage.label_offset, stop):
        if labels.get(pronunciation.start()) == target:
            ipa, _, _ = to_ipa(pronunciation[1].decode("ascii"))
            yield ipa


def render_interior(db, match, heading):
    bounds = None
    if db.execute("SELECT 1 FROM sqlite_master WHERE type='table' AND name='entry_locators'").fetchone():
        bounds = db.execute("""
            SELECT byte_start, byte_end FROM entry_locators
            WHERE entry_id = ? AND locator = ?
        """, (match.entry.entry_id, match.locator)).fetchone()
    passage = passage_at(match.entry.markup, *bounds) if bounds else None
    yield heading
    if passage is None:
        yield f"   Passage unavailable at CD locator 0x{match.locator:08x}."
        return
    for ipa in targeted_pronunciations(passage):
        yield f"   IPA /{ipa}/"
    for line in definition_lines(Entry(match.entry.entry_id, match.spelling, passage.markup)):
        yield f"   {line}"


def render_match(db, match, number):
    entry = match.entry
    headword = visible_spelling(entry, entry.headword)
    spelling = visible_spelling(entry, match.spelling)
    title = entry_title(entry, headword)
    if match.is_variant:
        yield from render_interior(db, match, f"{number}. {spelling} (in {title})")
        return
    heading = title if spelling == headword else f"{spelling} → {title}"
    yield f"{number}. {heading}"
    seen = set()
    while entry.entry_id not in seen:
        seen.add(entry.entry_id)
        for ipa, context in db.execute("""
            SELECT ipa, context FROM pronunciations WHERE entry_id = ? ORDER BY seq
        """, (entry.entry_id,)):
            yield f"   IPA /{ipa}/" + (f" ({context})" if context else "")
        for line in definition_lines(entry):
            yield f"   {line}"
        reference = cross_reference(entry)
        if reference is None:
            break
        target = resolve_reference(db, reference)
        if target is None or target.entry_id in seen:
            break
        yield f"   See {entry_title(target, visible_spelling(target, target.headword))}"
        entry = target


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("query", help="headword or a pattern using * and ?")
    parser.add_argument("--database", type=Path, default=DEFAULT_DATABASE,
                        help="path to the local OED SQLite database")
    args = parser.parse_args(argv)

    try:
        uri = args.database.resolve().as_uri() + "?mode=ro"
        with closing(sqlite3.connect(uri, uri=True)) as db:
            count = 0
            for count, match in enumerate(lookup(db, args.query), 1):
                if count > 1:
                    print()
                for line in render_match(db, match, count):
                    print(line)
        sys.stdout.flush()
    except BrokenPipeError:
        with open(os.devnull, "wb") as sink:
            os.dup2(sink.fileno(), sys.stdout.fileno())
        return 0
    except (OSError, ValueError, sqlite3.Error) as error:
        print(f"{parser.prog}: {error}", file=sys.stderr)
        return 2
    if not count:
        print(f"No headword found for {args.query!r}.", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
