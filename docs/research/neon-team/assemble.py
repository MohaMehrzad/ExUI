"""Rebuild the two offline HTML views with Python 3.10+ and Pandoc 3.9."""
from base64 import b64encode
from hashlib import sha256
from pathlib import Path
import json
import re
import subprocess

root=Path(__file__).resolve().parent
def read(name):
    return (root/name).read_text(encoding='utf-8')

def save(name,body):
    (root/name).write_text(body,encoding='utf-8')

def integrity(body):
    return "'sha256-"+b64encode(sha256(body.encode('utf-8')).digest()).decode('ascii')+"'"

data={k:json.loads(read(v)) for k,v in {
    'gpt':'evidence/gpt.json', 'sample':'evidence/sample.json',
    'memory':'memory-results.json','stress':'stress.json'}.items()}
data['agy']=[line.split('\t')[0] for line in read('evidence/accounts.tsv').splitlines()]
if not all(re.fullmatch('[a-z0-9.-]+',x) for x in [*data['gpt'],*data['agy']]):
    raise ValueError('Unexpected model identifier')
save('snapshot.js','const snapshot = '+json.dumps(data,indent=2,ensure_ascii=False)+'\n')
# Static, reviewed data only. No external scripts or styles required.
for page,template,styles,scripts in [
    ('index.html',read('lab-template.html'),'style.css',['snapshot.js','lab.js','view.js']),
    ('study.html',None,'report.css',[])
]:
    if template is None:
        body=subprocess.run(['pandoc','-f','gfm','-t','html5','--wrap=none',
            '--syntax-highlighting=none','RESEARCH.md'],cwd=root,text=True,
            capture_output=True,check=True).stdout
        links=''.join(f'<li><a href="#{anchor}">{label}</a></li>'
            for anchor,label in re.findall(r'<h2 id="([^"]+)">([^<]+)</h2>',body))
        body=body.replace(' style="text-align: right;"','')
        body=body.replace('<table>','<div class="scroll" tabindex="0"><table>').replace('</table>','</table></div>')
        template=f'''<!doctype html><html lang="en"><meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'self'; script-src 'self'; base-uri 'none'">
<title>ExUI · Team research</title><link rel="stylesheet" href="report.css">
<body><nav aria-label="Contents"><a href="index.html">← ExUI Team lab</a><strong>RESEARCH</strong><ul>{links}</ul></nav><main>{body}</main></body></html>'''
    css=read(styles)
    template=template.replace("style-src 'self'","style-src "+integrity(css))
    template=template.replace(f'<link rel="stylesheet" href="{styles}">','<style>'+css+'</style>')
    hashes=[]
    for name in scripts:
        source=read(name)
        if '</script' in source.lower():
            raise ValueError('Invalid inline script')
        hashes.append(integrity(source))
        template=template.replace(f'<script src="{name}"></script>','<script>'+source+'</script>')
    template=template.replace("script-src 'self'","script-src "+(' '.join(hashes) or "'none'"))
    save(page,template)
