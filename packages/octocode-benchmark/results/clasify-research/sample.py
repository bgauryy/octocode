"""Make a deterministic, label-balanced sample from saved public metadata."""
import collections
import hashlib
import json
import pathlib
import re
import sys
import xml.etree.ElementTree as ET

root = pathlib.Path(sys.argv[1])
topics = json.loads(pathlib.Path(__file__).with_name('topics.json').read_text())


def digest(s):
    return hashlib.sha256(s.encode()).hexdigest()


def github():
    body = (root / 'go').read_text()
    sections = re.split('^## ', body, flags=re.M)[1:]
    for section in sections:
        label = section.splitlines()[0]
        if label not in topics['github']:
            continue
        for match in re.finditer(r'^[-*] \[[^\]]+\]\(https://github\.com/([\w.-]+/[\w.-]+)/?\) - (.+)$', section, re.M):
            repo, description = match.groups()
            yield label, repo.lower(), re.sub(r'\[([^\]]+)\]\([^)]+\)', r'\1', description)


def arxiv():
    for label in topics['arxiv']:
        for entry in ET.parse(root / (label + '.xml')).findall('{*}entry'):
            if entry.find('{*}primary_category').get('term') == 'cs.' + label:
                yield label, entry.findtext('{*}id').split('/abs/')[1], entry.findtext('{*}title')


for domain, items in [('github', list(github())), ('arxiv', list(arxiv()))]:
    counts = collections.Counter(ref for _, ref, _ in items)
    texts = collections.Counter(' '.join(text.split()).casefold() for _, _, text in items)
    rows = []
    for label in topics[domain]:
        pool = []
        for category, ref, text in items:
            text = ' '.join(text.split())
            if category == label and counts[ref] == 1 and texts[text.casefold()] == 1 and text:
                pool.append(dict(label=label, ref=ref, text=text, digest=digest(text)))
        selected = sorted(pool, key=lambda x: digest('sample1:' + x['ref']))[:40]
        assert len(selected) == 40, (label, len(pool))
        rows.extend(selected)
    for part, offset in [('dev', 0), ('test', 1)]:
        batch = sorted(rows[offset::2], key=lambda x: digest('order1:' + x['ref']))
        (root / f'{domain}-{part}.json').write_text(json.dumps(batch, ensure_ascii=False))
        print(domain, part, len(batch), digest(json.dumps(batch, sort_keys=True)))
