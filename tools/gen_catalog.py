#!/usr/bin/env python3
"""Generate src/catalog.rs from a checkout of psygreg/scripts (LinuxToys).

Usage: gen_catalog.py [SCRIPTS_DIR]   (default: /tmp/lt-scripts)
Reproducible data pipeline for cosmic-toys. Fixes applied vs raw LinuxToys:
  - skip non-app root scripts (pdefaults/sysup -> the junk "." category)
  - flatpak id extraction skips flags (--skip-user) and freedesktop runtimes
  - native-arch package preferred when its name matches the app; else flatpak
  - dedup by app name (prefer the variant with a native paru install)
  - hand overrides for apps with non-flathub / fork-shadowing installs
"""
import os, re, sys, json

SCRIPTS = sys.argv[1] if len(sys.argv) > 1 else "/tmp/lt-scripts"
OUT = os.path.join(os.path.dirname(__file__), "..", "src", "catalog.rs")

CATNAMES = {
 'chat':'Чат / Мессенджеры','devs':'Разработка','drivers':'Драйверы','edu':'Образование',
 'extra':'Системные твики','game':'Гейминг','office':'Офис / Креатив',
 'repos':'Репозитории / Пакетники','sysadm':'Sysadmin','utils':'Утилиты',
 'utils/privacy':'Приватность / VPN','utils/peripherals':'Периферия / RGB','devs/ides':'IDE / Редакторы'}
ORDER = ['game','utils/privacy','devs','devs/ides','utils','office','chat','drivers',
         'extra','repos','sysadm','utils/peripherals','edu']

# Hand overrides keyed by app name -> install command ('' = Репо-only)
OVERRIDES = {
 'GeForce NOW': '',      # custom NVIDIA flatpak remote, not flathub
 'Gamescope': '',        # Kira runs a -git fork at /usr/bin/gamescope; don't shadow it
 'MangoJuice': '',       # script only sets up MangoHud; link upstream instead
}
RUNTIME_RE = re.compile(r'(org\.freedesktop\.(Sdk|Platform)|\.VulkanLayer\.|\.VAAPI\.|\.Compat\.|\.GL\.)')
DENY = ('-ce','-ce-cli','containerd.io','docker-buildx-plugin','docker-compose-plugin','podman-compose')

def host(url): return url.split('//')[-1].split('/')[0] if url else ''

def extract(stem, name, txt):
    arch, generic, flat = [], [], None
    guard = [None]
    for ln in txt.splitlines():
        st = re.sub(r'#.*$', '', ln).strip()
        m = re.search(r'pkg_flat\s+(.+)', st)
        if m and flat is None:
            for tok in m.group(1).split():
                if tok.startswith('-'): continue
                if '$' in tok or '"' in tok: continue
                if RUNTIME_RE.search(tok): continue
                if '.' in tok:
                    flat = tok.split('/')[0]; break
        if re.match(r'(if|elif)\b', st):
            if re.search(r'is_(arch|cachy)', st): cur='arch'
            elif re.search(r'is_(fedora|debian|suse|ostree|solus|ubuntu)', st): cur='other'
            else: cur='any'
            if st.startswith('elif'):
                if guard: guard[-1]=cur
                else: guard.append(cur)
            else: guard.append(cur)
        elif re.match(r'else\b', st):
            if guard: guard[-1]='archfallback' if guard[-1]=='other' else 'any'
        elif re.match(r'fi\b', st):
            if len(guard)>1: guard.pop()
            else: guard=[None]
        for mm in re.finditer(r'pkg_install\s+([A-Za-z0-9 ._+-]+)', st):
            pk=[t for t in mm.group(1).split() if t and not t.startswith('-')]
            ctx=guard[-1]
            if ctx in ('arch','archfallback'): arch+=pk
            elif ctx in (None,'any'): generic+=pk
        mp=re.search(r'(?:paru|yay|sudo pacman)\s+-S\s+([A-Za-z0-9 ._+-]+)', st)
        if mp and guard[-1] in ('arch','archfallback',None,'any'):
            arch+=[t for t in mp.group(1).split() if t and not t.startswith('-') and t!='y']
    def clean(l):
        seen=set(); o=[]
        for x in l:
            if x and x not in seen and '$' not in x and not any(b in x for b in DENY):
                seen.add(x); o.append(x)
        return o
    arch, generic = clean(arch), clean(generic)
    bases=[name.replace(' ','').replace('-','').lower(), stem.replace('-','').lower()]
    def match(pk): return any(b in p.replace('-','').lower() or p.replace('-','').lower() in b
                              for p in pk if len(p)>2 for b in bases if len(b)>2)
    if arch and match(arch): return 'paru -S --needed '+' '.join(arch)
    if generic and match(generic): return 'paru -S --needed '+' '.join(generic)
    if flat: return f'flatpak install -y flathub {flat}'
    if arch: return 'paru -S --needed '+' '.join(arch)
    if generic: return 'paru -S --needed '+' '.join(generic)
    return ''

def load_valid_scripts():
    # Stems the LinuxToys CLI (`linuxtoys --install --script`) accepts. Generated
    # via `linuxtoys -l`. If absent, every stem is treated as valid.
    path=os.path.join(os.path.dirname(__file__),'lt_valid_scripts.txt')
    try:
        return set(open(path).read().split())
    except FileNotFoundError:
        return None

def collect():
    valid=load_valid_scripts()
    cats={}
    for dp,_,fs in os.walk(SCRIPTS):
        if '.git' in dp: continue
        rel=os.path.relpath(dp, SCRIPTS)
        if rel=='.': continue            # B1: skip root scripts (pdefaults/sysup junk)
        for f in sorted(fs):
            if not f.endswith('.sh'): continue
            p=os.path.join(dp,f); stem=f[:-3]
            txt=open(p,encoding='utf-8',errors='ignore').read()
            head=txt[:700]
            nm=(re.search(r'#\s*name:\s*(.+)',head) or [None,stem])[1].strip()
            repo=(re.search(r'#\s*repo:\s*(\S+)',head) or [None,''])[1].strip()
            compat=(re.search(r'#\s*compat:\s*(.+)',head) or [None,''])[1].strip()
            cat=rel if rel in CATNAMES else rel
            inst = OVERRIDES[nm] if nm in OVERRIDES else extract(stem, nm, txt)
            cats.setdefault(cat,{})
            broken = bool(compat and compat.lower() in ('none','no'))
            script = stem if (valid is None or stem in valid) else ''
            entry={'name':nm,'host':host(repo),'url':repo,'install':inst,'script':script,'broken':broken}
            # B4: dedup by name; prefer the variant with a native paru install
            if nm in cats[cat]:
                old=cats[cat][nm]
                if (not old['install'].startswith('paru')) and inst.startswith('paru'):
                    cats[cat][nm]=entry
            else:
                cats[cat][nm]=entry
    return cats

def esc(s): return s.replace('\\','\\\\').replace('"','\\"')

def main():
    cats=collect()
    out=["// AUTO-GENERATED by tools/gen_catalog.py from psygreg/scripts (LinuxToys). Do not edit by hand.\n",
         "#![allow(dead_code)]\n",
         "pub struct App { pub name: &'static str, pub host: &'static str, pub url: &'static str, pub install: &'static str, pub script: &'static str, pub broken: bool }\n",
         "pub struct Category { pub id: &'static str, pub title: &'static str, pub items: &'static [App] }\n\n",
         "pub static CATALOG: &[Category] = &[\n"]
    total=ninst=0
    for c in ORDER:
        if c not in cats: continue
        items=sorted(cats[c].values(), key=lambda x:x['name'].lower())
        out.append(f'    Category {{ id: "{c}", title: "{esc(CATNAMES.get(c,c))}", items: &[\n')
        for it in items:
            total+=1
            if it['install']: ninst+=1
            out.append(f'        App {{ name: "{esc(it["name"])}", host: "{esc(it["host"])}", '
                       f'url: "{esc(it["url"])}", install: "{esc(it["install"])}", '
                       f'script: "{esc(it["script"])}", '
                       f'broken: {str(it["broken"]).lower()} }},\n')
        out.append('    ] },\n')
    out.append("];\n")
    open(os.path.normpath(OUT),'w',encoding='utf-8').write(''.join(out))
    print(f"catalog.rs: {total} apps, {ninst} installable, {len(ORDER)} categories (junk '.' dropped)")

if __name__=='__main__': main()
