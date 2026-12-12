#!/usr/bin/env python3
"""Check the diagnostic handbook against its typed code and exit registries."""

import collections
import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parents[3]


def fail(message):
    raise ValueError(message)


def matches(pattern, text, label):
    values = re.findall(pattern, text, re.MULTILINE)
    if not values:
        fail(f"could not read {label}")
    return values


def check():
    registry = (ROOT / 'kio-rs/src/codes.rs').read_text()
    statuses = (ROOT / 'kio-rs/src/exit_code.rs').read_text()
    macro = registry.split('problem_codes! {', 1)[1]
    sections = {}
    for name in ('families', 'details', 'warnings'):
        match = re.search(rf'\b{name}\s*\{{([^}}]*)\}}', macro, re.DOTALL)
        if not match:
            fail(f'missing registry section {name}')
        sections[name] = match.group(1)
    status_pairs = matches(r'ExitCode::(\w+)\s*=>\s*(\d+)\s*,', statuses, 'exit code mapping')
    by_status = dict(status_pairs)
    if len(by_status) != len(status_pairs) or len(set(by_status.values())) != len(status_pairs):
        fail('duplicate exit-code variants or numbers')
    for name, body in sections.items():
        pattern = (r'\w+\s*=>\s*"[a-z0-9-]+";' if name == 'warnings'
                   else r'\w+\s*=>\s*"[a-z0-9-]+",\s*\w+;')
        for line in body.splitlines():
            line = line.strip()
            if line and not line.startswith('//') and not re.fullmatch(pattern, line):
                fail(f'unrecognized registry row in {name}: {line}')
    rows = []
    for name in ('families', 'details'):
        rows += matches(r'^\s*(\w+)\s*=>\s*"([a-z0-9-]+)",\s*(\w+);', sections[name], name)
    warnings = matches(r'^\s*(\w+)\s*=>\s*"([a-z0-9-]+)";', sections['warnings'], 'warnings')
    keywords = [slug for _, slug, _ in rows] + [slug for _, slug in warnings]
    if len(set(keywords)) != len(keywords):
        fail('duplicate registry keywords')
    expected_entries = {f'{key}.md' for key in keywords}
    actual_entries = {p.name for p in (ROOT / 'docs/codes/entries').glob('*.md')}
    if actual_entries != expected_entries:
        fail(f'entry mismatch: missing {sorted(expected_entries - actual_entries)}, extra {sorted(actual_entries - expected_entries)}')
    for keyword in keywords:
        article = ROOT / 'docs/codes/entries' / f'{keyword}.md'
        with article.open(encoding='utf-8') as source:
            if source.readline().rstrip('\n') != f'# {keyword}':
                fail(f'{article.name}: expected article title "# {keyword}"')
    index = (ROOT / 'docs/codes/README.md').read_text()
    linked_entries = matches(r'\[([a-z0-9-]+)\]\(entries/([a-z0-9-]+)\.md\)', index, 'handbook index links')
    if any(label != target for label, target in linked_entries):
        fail('handbook index keyword links to a different article')
    if collections.Counter(target for _, target in linked_entries) != collections.Counter(keywords):
        fail('handbook index must link each keyword entry exactly once')
    if not re.search(r'\]\(exit-codes\.md(?:#[^)]*)?\)', index):
        fail('handbook index must link the exit-code reference')
    contract = (ROOT / 'specs/exit-codes.md').read_text()
    if '](../docs/codes/exit-codes.md)' not in contract:
        fail('exit-status contract must link the canonical numeric reference')
    document = (ROOT / 'docs/codes/exit-codes.md').read_text()
    headings = list(re.finditer(r'^## (\d+)\. [^\n]+$', document, re.MULTILINE))
    numbers = [h.group(1) for h in headings]
    if collections.Counter(numbers) != collections.Counter(by_status.values()):
        fail(f'exit sections differ from ExitCode mapping: {numbers}')
    assigned = collections.defaultdict(set)
    for _, slug, status in rows:
        if status not in by_status:
            fail(f'{slug} refers to unknown exit category {status}')
        assigned[by_status[status]].add(slug)
    for i, heading in enumerate(headings):
        body = document[heading.end():headings[i + 1].start() if i + 1 < len(headings) else len(document)]
        links = re.findall(r'\]\(entries/([a-z0-9-]+)\.md(?:#[^)]*)?\)', body)
        if heading.group(1) == by_status['WarningsDenied'] and not re.search(r'\]\(README\.md#warnings\)', body):
            fail('warnings-denied section must link README.md#warnings')
        if collections.Counter(links) != collections.Counter(assigned[heading.group(1)]):
            fail(f'exit {heading.group(1)} links {links}; expected {sorted(assigned[heading.group(1)])}')
    print('handbook inventory: registry, entries, index, exit sections and category links agree')


if __name__ == '__main__':
    try:
        check()
    except (OSError, ValueError, IndexError) as error:
        sys.exit(f'handbook inventory: {error}')
