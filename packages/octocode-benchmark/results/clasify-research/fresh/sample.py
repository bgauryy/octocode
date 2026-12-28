"""Build disjoint public pools. Network access requires --download or --images."""
import argparse
import collections
import hashlib
import json
from pathlib import Path
import re
import subprocess
import time
from urllib.parse import urljoin
import xml.etree.ElementTree as ET

here = Path(__file__).resolve().parent
parser = argparse.ArgumentParser()
parser.add_argument('root', type=Path)
parser.add_argument('--images', action='store_true')
parser.add_argument('--download', action='store_true', help='Fetch pinned GitHub files and public arXiv feeds')
args = parser.parse_args()
root = args.root
sha = lambda x: hashlib.sha256(x.encode() if isinstance(x, str) else x).hexdigest()
read = lambda f: json.loads(f.read_text())
github = ['Command Line', 'Data Structures and Algorithms', 'Database', 'Networking', 'Text Processing', 'Web Frameworks']
arxiv = list(read(here.parent / 'topics.json')['arxiv'])
old = [r for f in ('github', 'arxiv') for split in ('dev', 'test')
       for r in read(here.parent / f'{f}-{split}.json')['rows']]
def norm(ref):
    return re.sub(r'v\d+$', '', ref) if '/' not in ref else ref.lower()

refs = {norm(r[0]) for r in old}
digests = {r[2] for r in old}
exclude = re.compile(r'cryptograph|vulnerabilit|malware|exploit|jailbreak|hacking|penetration test|attack|password|credential|genomic|drug discovery|biosecurity|phishing|security scan|ransomware|pathogen', re.I)

def download(name, url):
    path = root / name
    if path.exists():
        return
    temp = path.with_suffix('.part')
    subprocess.run(['curl', '-fsSL', '--max-time', '70', '--retry', '2', '--retry-delay', '6',
                    url, '-o', str(temp)], check=True)
    temp.rename(path)


if args.download:
    root.mkdir(parents=True, exist_ok=True)
    download('go', 'https://raw.githubusercontent.com/avelino/awesome-go/38edc7d5736620a3f0eb32a69e65582cc3485252/README.md')
    download('icons.json', 'https://raw.githubusercontent.com/hfg-gmuend/openmoji/122132b88b586f31f75e50794908a81c9718314e/data/openmoji.json')
    for category in arxiv:
        download(category + '.xml', f'https://export.arxiv.org/api/query?search_query=cat%3Acs.{category}'
                 '+AND+submittedDate%3A%5B202501010000+TO+202512312359%5D&sortBy=submittedDate&sortOrder=descending&max_results=200')
        time.sleep(3.3)


def candidates():
    for sec in re.split('^## ', (root/'go').read_text(), flags=re.M)[1:]:
        label = sec.splitlines()[0]
        if label in github:
            for ref, text in re.findall(r'^[-*] \[[^\]]+\]\(https://github\.com/([\w.-]+/[\w.-]+)/?\) - (.+)$', sec, re.M):
                yield label, ref.lower(), re.sub(r'\[([^\]]+)\]\([^)]+\)', r'\1', text)
    for label in arxiv:
        for r in ET.parse(root / (label+'.xml')).findall('{*}entry'):
            if r.find('{*}primary_category').get('term') == 'cs.'+label:
                yield label, r.findtext('{*}id').split('/abs/')[1], r.findtext('{*}title')

items = [(k,ref,' '.join(text.split())) for k,ref,text in candidates()]
counts = collections.Counter(norm(ref) for _,ref,_ in items)
texts = collections.Counter(text.casefold() for _,_,text in items)
groups = collections.defaultdict(list)
for label,ref,text in items:
    if (norm(ref) in refs or sha(text) in digests or not text or exclude.search(text)
        or counts[norm(ref)] != 1 or texts[text.casefold()] != 1):
        continue
    groups[label].append(dict(label=label,ref=ref,text=text,digest=sha(text)))
for label, group in groups.items():
    group.sort(key=lambda r: sha('fresh1:'+r['ref']))
    print(label, len(group),flush=True)
    assert len(group)>=60
for domain,labels in [('github',github),('arxiv',arxiv)]:
    for part in range(3):
        rows = [r for label in labels for r in groups[label][20*part:20*(part+1)]]
        rows.sort(key=lambda r:sha('order2:'+r['ref']))
        assert len(rows)==120
        (root/f'{domain}-{part}.json').write_text(json.dumps(rows))

def fetch(url, file):
    if file.exists():
        return True
    temp = file.with_suffix('.part')
    status = subprocess.run(['curl','-sf','--max-time','35',url,'-o',str(temp)]).returncode
    if url.startswith('https://arxiv.org/'):
        time.sleep(3.2)
    if status == 0:
        temp.rename(file)
        return True
    temp.unlink(missing_ok=True)
    return False

def visuals():
    seen = set()
    # Preserve the sampled set even if a previously unavailable paper gains an HTML version.
    lock = {item['ref']: item for item in read(here / 'visuals.json')}
    for label in ['IR','SE','DB','RO']:
        n = 0
        for row in groups[label][60:]:
            ref = row['ref']
            if ref not in lock:
                continue
            url = 'https://arxiv.org/html/'+ref
            page = root/(ref+'.html')
            if not fetch(url,page):
                continue
            body = page.read_text()
            img = re.search(r'<img [^>]*src="([^"]+\.(?:png|jpe?g))"',body,re.I)
            if not img:
                continue
            link = urljoin(url,img[1])
            if not link.startswith(url+'/'):
                continue
            path = root/(ref+Path(link).suffix)
            if not fetch(link,path):
                continue
            content = path.read_bytes()
            if not content.startswith((b'\x89PNG',b'\xff\xd8')) or sha(content) in seen:
                continue
            seen.add(sha(content))
            yield dict(**row, domain='figure',url=link,path=path.name,image=sha(content))
            n+=1
            if n==4:
                break
        assert n==4,label
    icons = read(root/'icons.json')
    for label in ['tool','transport-ground','musical-instrument','food-fruit']:
        icons.sort(key=lambda r:sha('symbol1:'+r['hexcode']))
        n=0
        for r in icons:
            if r['subgroups']!=label:
                continue
            ref=r['hexcode']
            url='https://raw.githubusercontent.com/hfg-gmuend/openmoji/122132b88b586f31f75e50794908a81c9718314e/color/72x72/'+ref+'.png'
            if ref not in lock:
                continue
            path=root/(ref+'.png')
            if not fetch(url,path):
                continue
            assert sha(path.read_bytes()) not in seen
            seen.add(sha(path.read_bytes()))
            yield dict(domain='icon',label=label,ref=ref,text=r['annotation'],digest=sha(r['annotation']),
                       url=url,path=path.name,image=sha(path.read_bytes()))
            n+=1
            if n==4:
                break
        assert n==4,label
if args.images:
    records = list(visuals())
    assert [{k:v for k,v in row.items() if k != 'text'} for row in records] == read(here / 'visuals.json')
    with (root/'visuals.jsonl').open('w') as out:
        for item in records:
            print(item['domain'],item['ref'],flush=True)
            print(json.dumps(item),file=out,flush=True)
