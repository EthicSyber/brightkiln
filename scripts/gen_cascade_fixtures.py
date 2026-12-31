#!/usr/bin/env python3
"""Makes tests/assets/web/css_cascade.json.gz: what Chrome computes for the pages of web-platform-tests, and for random ones.

    python scripts/gen_cascade_fixtures.py wpt/css [--chrome /usr/bin/google-chrome]

Needs Playwright and a folder with web-platform-tests' `css` (the files a test loads are found beside it). It is for a developer's
machine, not for the build: the tests read the file it writes.

A test page is run with its JavaScript. Each time it asks `getComputedStyle` for a value, the page is kept as it is then, without
its scripts, with the element, the property and the value. A value is used only if the page alone gives it too. The values are those of
elements that are not laid out (the root is hidden), as nothing is laid out here.
"""
import argparse
import collections
import functools
import gzip
import http.server
import json
import os
import random
import re
import threading

from playwright.sync_api import sync_playwright

OUT = os.path.join(os.path.dirname(os.path.dirname(os.path.abspath(__file__))), "tests", "assets", "web", "css_cascade.json.gz")
FOLDERS = ["css-align", "css-backgrounds", "css-box", "css-cascade", "css-color", "css-color-adjust", "css-display",
           "css-flexbox", "css-fonts", "css-inline", "css-lists", "css-logical", "css-nesting", "css-overflow", "css-position",
           "css-sizing", "css-tables", "css-text", "css-text-decor", "css-ui", "css-values", "css-variables", "css-writing-modes",
           "cssom", "mediaqueries", "selectors"]
# What is left out: colours made from other colours, if(), and other things that no page here can answer.
FILES_OUT = re.compile("relative-color|if-conditionals|progress-computed|system-color-compute")
PAGES_OUT = re.compile(r"\(from |\bfrom\b [a-z(#]|@property|@keyframes|sibling-|font-tech|font-format|at-rule\(")
RANDOM = range(5000, 5160)
# (random pages where Chrome has a mistake or a habit of its own: see dev/sandbox.md)
RANDOM_OUT = {5013, 5068, 5075, 5090}

HOOK = r"""
(()=>{ const real=window.getComputedStyle; window.__log=[]; let last=null,n=0;
 function snap(){ const d=document.documentElement.cloneNode(true); const all=[...document.querySelectorAll('*')], cl=[d,...d.querySelectorAll('*')];
  const keep=new Map(); cl.forEach((e,i)=>{keep.set(e,all[i])}); const walk=document.createTreeWalker(d,NodeFilter.SHOW_COMMENT|NodeFilter.SHOW_TEXT); const gone=[]; while(walk.nextNode()){const t=walk.currentNode; if(t.nodeType==8) gone.push(t); else if(!t.data.trim()) t.data=' ';} gone.forEach(t=>t.remove()); d.querySelectorAll('script,#log,title,meta,link:not([rel~=stylesheet])').forEach(e=>e.remove());
  const left=[d,...d.querySelectorAll('*')]; const idx=new Map(left.map((e,i)=>[keep.get(e),i])); return [(document.compatMode=='CSS1Compat'?'<!doctype html>':'')+d.outerHTML,idx]; }
 window.getComputedStyle=function(e,p){ const s=real.call(window,e,p); if(p||e.getRootNode()!==document) return s;
  const rec=(k,v)=>{ if(n++>4000) return; const [h,idx]=snap(); if(idx.has(e)) window.__log.push([h,idx.get(e),k,v]); };
  return new Proxy(s,{get(t,k){ let v=t[k]; if(typeof v==='function'){ if(k==='getPropertyValue') return q=>{const r=t.getPropertyValue(q); rec(q,r); return r}; return v.bind(t);}
   if(typeof k==='string'&&typeof v==='string'&&k!=='cssText'){ rec(k.replace(/[A-Z]/g,c=>'-'+c.toLowerCase()).replace(/^webkit/,'-webkit'),v);} return v; }}); };
})();
"""
VALUES = """([asked, hidden]) => {
  if (hidden) { const s = new CSSStyleSheet(); s.replaceSync(':root { display: none !important }'); document.adoptedStyleSheets = [s]; }
  const all = [...document.querySelectorAll('*')];
  return asked.map(([i, name]) => all[i] ? getComputedStyle(all[i]).getPropertyValue(name) : null);
}"""


def wpt_pages(browser, folder):
    """Each page that a test makes, with what it asks."""
    root = os.path.dirname(os.path.abspath(folder))

    class Quiet(http.server.SimpleHTTPRequestHandler):
        def log_message(self, *args):
            pass

    handler = functools.partial(Quiet, directory=root)
    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), handler)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    context = browser.new_context(viewport={"width": 800, "height": 600})
    plain = browser.new_context(viewport={"width": 800, "height": 600}).new_page()
    for name in FOLDERS:
        for where, _, files in sorted(os.walk(os.path.join(folder, name))):
            for file in sorted(files):
                path = os.path.join(where, file)
                if not file.endswith((".html", ".htm")) or "testharness" not in open(path, errors="replace").read():
                    continue
                rel = "css/" + os.path.relpath(path, folder).replace(os.sep, "/")
                page = context.new_page()
                page.add_init_script(HOOK)
                try:
                    page.goto(f"http://127.0.0.1:{server.server_port}/{rel}", wait_until="load", timeout=8000)
                    page.wait_for_timeout(250)
                    log = page.evaluate("window.__log")
                except Exception as error:  # (a test that never ends, say)
                    print(rel, error)
                    log = []
                page.close()
                pages = {}
                for html, i, prop, value in log:
                    pages.setdefault(html, {})[(i, prop)] = value
                for html, asked in pages.items():
                    plain.set_content(html)
                    keys = [list(k) for k in asked]
                    now, hidden = plain.evaluate(VALUES, [keys, False]), plain.evaluate(VALUES, [keys, True])
                    checks = [[i, prop, h] for ((i, prop), v), n, h in zip(asked.items(), now, hidden) if n == v and (i or h == v)]
                    if checks:
                        yield rel, html, checks
    server.shutdown()


def random_pages(browser):
    """Pages with sheets, layers, nested rules, variables and values of all kinds, and the values that most elements do not have."""
    page = browser.new_context(viewport={"width": 800, "height": 600}).new_page()
    names = page.evaluate("[...getComputedStyle(document.documentElement)]")
    # (the font at the start is another here, and Chrome has no `match-parent` and its own idea of tables that scroll)
    own = {"font-family", "text-align", "overflow-x", "overflow-y"}
    names = [n for n in names if n in PROPERTIES and n not in own] + ["--a", "--b", "--c", "--d"]
    read = []
    for seed in RANDOM:
        if seed not in RANDOM_OUT:
            html = Pages(seed).page()
            page.set_content(html)
            count = page.evaluate("document.querySelectorAll('*').length")
            keys = [[i, n] for i in range(1, count) for n in names]
            read.append((html, list(zip(keys, page.evaluate(VALUES, [keys, True])))))
    seen = collections.defaultdict(collections.Counter)
    for _, values in read:
        for (_, name), value in values:
            seen[name][value] += 1
    usual = {name: values.most_common(1)[0][0] for name, values in seen.items()}
    for html, values in read:
        yield "random", html, [[i, name, value] for (i, name), value in values if value != usual[name]]


def shared(texts):
    """How long the start and the end are that all have."""
    start = len(os.path.commonprefix(texts))
    return start, len(os.path.commonprefix([t[start:][::-1] for t in texts]))


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("css", help="web-platform-tests' css folder")
    parser.add_argument("--chrome", help="the browser to run")
    args = parser.parse_args()
    files = collections.OrderedDict()
    with sync_playwright() as p:
        browser = p.chromium.launch(executable_path=args.chrome)
        for source in (wpt_pages(browser, args.css), random_pages(browser)):
            for file, html, checks in source:
                checks = [c for c in checks if c[1] in PROPERTIES or c[1] in SHORTHANDS or c[1].startswith("--")
                          or re.search("(-|^)(inline|block)", c[1])]
                if checks and not FILES_OUT.search(file) and not PAGES_OUT.search(html):
                    files.setdefault(file, []).append((html, checks))
        browser.close()
    out = []
    for file, pages in files.items():
        start, end = shared([html for html, _ in pages])
        first = pages[0][0]
        out.append({"file": file, "start": first[:start], "end": first[len(first) - end:],
                    "pages": [[html[start:len(html) - end], checks] for html, checks in pages]})
    text = json.dumps(out, separators=(",", ":"), ensure_ascii=False).encode()
    with open(OUT, "wb") as f:
        f.write(gzip.compress(text, 9, mtime=0))
    print(len(files), "files,", sum(len(c) for p in files.values() for _, c in p), "values")


PROPERTIES = """
direction align-content align-items align-self aspect-ratio background-attachment background-clip background-color background-
image background-origin background-position background-repeat background-size border-bottom-color border-bottom-left-radius
border-bottom-right-radius border-bottom-style border-bottom-width border-collapse border-left-color border-left-style border-
left-width border-right-color border-right-style border-right-width border-spacing border-top-color border-top-left-radius
border-top-right-radius border-top-style border-top-width bottom box-shadow box-sizing caption-side clear color color-scheme
column-gap direction display empty-cells flex-basis flex-direction flex-grow flex-shrink flex-wrap float font-family font-size
font-stretch font-style font-variant-caps font-weight height hyphens justify-content justify-items justify-self left letter-
spacing line-height list-style-image list-style-position list-style-type margin-bottom margin-left margin-right margin-top
max-height max-width min-height min-width opacity order outline-color outline-offset outline-style outline-width overflow-wrap
overflow-x overflow-y padding-bottom padding-left padding-right padding-top position right row-gap tab-size table-layout text-
align text-decoration-color text-decoration-line text-decoration-style text-decoration-thickness text-indent text-overflow
text-shadow text-transform text-wrap-mode text-wrap-style top unicode-bidi vertical-align visibility white-space-collapse
width word-break word-spacing writing-mode z-index
""".split()
SHORTHANDS = """
margin padding inset border border-width border-style border-color outline border-radius font flex flex-flow list-style gap overflow
place-content place-items place-self text-wrap text-decoration white-space border-top border-left border-right border-bottom
background-position grid-gap
""".split()

# ---- random pages

C=['red','#f80','#1234','rgb(10 20 30)','rgb(10,20,30,.5)','rgba(10%,20%,30%,50%)','hsl(120deg 50% 50%)','hsl(200,40%,60%,.3)','hwb(90 10% 20%)','lab(50% 40 -20)','lch(60% 30 200)','oklab(.6 .1 -.1)','oklch(.7 .1 150)','color(srgb 1 .5 0)','color(display-p3 1 .5 0 / .4)','currentcolor','transparent','CanvasText','ButtonFace','color-mix(in srgb, red, blue 30%)','color-mix(in oklch, #f80 20%, currentcolor)','color-mix(in hsl longer hue, red, blue)','light-dark(red, blue)','Red','rebeccapurple','rgb(300 -5 none)','lab(none none none)','rgb(calc(1px / 1px) 2 3)','hsl(none 50% 50%)','hwb(20 none 10% / none)','color(xyz .2 .3 .4)','#12','redd','rgb(1 2)','rgb(1,2 3)']
L=['0','1px','2em','3rem','10%','1in','1cm','2mm','3pt','1pc','4q','5vw','6vh','1vmin','2vmax','calc(1px + 2em)','calc(10% + 5px)','calc(2 * (3px - 1em))','min(10px, 2em)','max(1%, 3px)','clamp(1px, 2em, 20px)','calc(10px / 4)','-3px','-10%','5','1vi','2vb','1dvh','1svw','round(up, 7px, 5px)','calc(1px * sin(30deg))','calc(infinity * 1px)','calc(1px + 1)','mod(18px, 5px)','abs(-4px)','calc(1px*sign(2em - 1px))','hypot(3px,4px)','.5px','.3px','1.7px','calc(-1 * 5px)']
KW={
'direction':['ltr','rtl'],'writing-mode':['horizontal-tb','vertical-rl','vertical-lr','sideways-rl','sideways-lr'],
'color-scheme':['normal','light','dark','light dark','only dark','foo'],
'font-size':['small','medium','x-large','xxx-large','larger','smaller','120%','.8em','20px','1.2rem','calc(1em + 2px)','xx-small'],
'font-family':['serif','Arial, sans-serif','"A b", cursive','A  b','Foo-Bar, "serif"','inherit, x','system-ui','A 1b'],
'font-weight':['bold','bolder','lighter','normal','400','950','1001','0','calc(100 * 3)','350'],
'font-style':['italic','oblique','oblique 10deg','oblique 100deg','normal','oblique calc(5deg * 2)'],
'font-stretch':['condensed','120%','expanded','-1%','normal'],
'font-variant':['small-caps','normal'],
'line-height':['normal','1.5','20px','150%','2em','calc(1 + .2)','calc(1em + 5%)','-1'],
'letter-spacing':['normal','1px','.1em','0'],'word-spacing':['normal','2px','1em'],
'text-align':['left','right','center','justify','start','end'],'text-indent':['1em','10%','calc(1px + 5%)'],
'text-transform':['uppercase','capitalize','none','lowercase uppercase'],
'white-space':['pre','nowrap','normal','pre-wrap','pre-line','break-spaces','preserve nowrap'],
'text-decoration':['underline','none','underline red','line-through dotted 2px','overline underline wavy blue','underline underline'],
'text-decoration-line':['underline overline','none'],'text-decoration-thickness':['auto','from-font','2px','10%','.1em'],
'text-shadow':['none','1px 1px red','1px 2px 3px','red 1px 1px, 2px 2px 1em blue','1px'],
'list-style':['none','inside','square inside','"x" outside','url(a.png)','none none','decimal url(x)'],
'visibility':['hidden','visible','collapse'],'cursor':['pointer','url(a.cur), auto','default','url(a.cur) 1 2, help'],
'display':['block','inline','flex','inline-flex','grid','inline-grid','none','contents','table','inline-table','table-cell','list-item','flow-root','inline-block','block flow','inline flow-root','block flex','ruby','inline list-item','table-row','block grid'],
'position':['static','relative','absolute','fixed','sticky'],'float':['left','right','none','inline-start'],'clear':['both','left','inline-end','none'],
'box-sizing':['border-box','content-box'],
'width':['auto','min-content','max-content','fit-content',*L],'height':['auto',*L],'min-width':['auto',*L],'max-width':['none',*L],'max-height':['none',*L],
'margin':['auto','1px 2em','1px 2px 3px','0 auto','1px 2px 3px 4px','1px 2px 3px 4px 5px'],'padding':['1px 2em','10% 5px','-1px','3px'],
'top':['auto',*L],'left':['auto',*L],'inset':['0','auto 1px','10%'],
'border':['1px solid','solid red','none','thick double currentcolor','0','medium dashed #f80','2px','red 1px solid 2px'],
'border-top':['1px solid','none','3px dotted blue'],'border-width':['thin','1px 2px','medium','1.5px .2px 3em'],'border-style':['solid','none dotted','hidden','groove'],
'border-color':['red blue','currentcolor','#123 #456 #789'],'border-radius':['3px','1px 2px / 3px','10%','1em / 2em 3px','-1px'],'border-top-left-radius':['1px 2px','3em'],
'border-collapse':['collapse','separate'],'border-spacing':['1px','1px 2em','-1px'],
'outline':['1px solid red','auto','none','dashed','thick'],'outline-offset':['1px','-1em'],'outline-style':['auto','solid'],
'background':['red','none','url(a.png) no-repeat center / cover','url(x) 10px 20% #f80','red, blue','url(a), red','fixed content-box red','left 5px top 1em url(q) repeat-x','red blue'],
'background-position':['center','left 10%','right 1em bottom 2px','1px','center top','top left','10% 20px, 0 0','left left'],'background-size':['cover','10px','auto 2em','10px 20%, contain','auto'],'background-repeat':['repeat-x','no-repeat repeat','space round','no-repeat','repeat, repeat-y'],
'box-shadow':['none','1px 1px','inset 0 0 1em red','1px 2px 3px 4px blue, 0 0 2px','1px 1px -1px'],
'opacity':['.5','50%','2','-1','calc(.1 + .2)'],'overflow':['hidden','visible','clip','auto','hidden visible','clip auto','scroll'],'overflow-x':['clip','auto','visible'],'overflow-y':['scroll','clip'],
'vertical-align':['top','middle','2px','10%','super','baseline','1em'],
'z-index':['1','-3','auto','1.5','calc(1.5 + 1)','calc(3)'],
'flex':['1','none','auto','1 2 10px','0 0','1px','initial','2 1px','calc(1) 1'],'flex-direction':['row','column-reverse'],'flex-flow':['wrap','column nowrap','wrap row-reverse'],'flex-grow':['1','.5','-1'],'order':['1','-2','1.2'],
'gap':['1px','1em 2%','normal'],'justify-content':['center','space-between','safe center','left','baseline'],'align-items':['center','first baseline','last baseline','stretch','unsafe end','baseline'],'align-self':['auto','center','flex-end'],'justify-items':['legacy','legacy center','left','center'],'place-items':['center','start end','baseline'],'place-content':['center','space-around start'],
'aspect-ratio':['auto','1 / 2','auto 3','1.5','calc(2) / 4'],'tab-size':['4','10px','2em'],'object-fit':['cover','fill'],'pointer-events':['none','auto'],
'margin-inline':['1px 2px','auto','3em'],'margin-inline-start':['5px','1em'],'margin-block':['1px 2px'],'padding-inline-end':['7px'],'padding-block':['1em 2px'],'border-inline-start':['2px solid red'],'border-block-width':['1px 5px'],'inline-size':['10px','50%'],'block-size':['2em'],'inset-inline':['1px 2px'],'border-start-start-radius':['4px'],'min-inline-size':['3px'],
'unicode-bidi':['embed','isolate'],'overflow-wrap':['anywhere','break-word'],'word-break':['break-all','keep-all'],'hyphens':['auto','manual'],
'font':['12px serif','bold italic 1em/2 Arial, "x"','small-caps 700 larger serif','12px','oblique 5deg 12px/normal a','condensed 1em x'],
'user-select':['none'],'mix-blend-mode':['multiply'],
}
for p in ('color','background-color','border-left-color','outline-color','text-decoration-color'): KW[p]=C
KW['color']=C
for p in ('margin-top','margin-left','padding-left','padding-bottom','border-left-width','bottom','right','row-gap','column-gap'): KW[p]=L
WIDE=['initial','inherit','unset','revert','revert-layer']
TAGS=['div','p','span','b','a','ul','li','table','h1','q','em','section','font','td','i','u']
CLS=['x','y','z','w']; IDS=['a','b','c']
class Pages:
    def __init__(s,seed): s.r=random.Random(seed)
    def sel1(s,d=0):
        r=s.r; o=''
        if r.random()<.5: o=r.choice(TAGS+['*'])
        while not o or r.random()<.35:
            k=r.random()
            if k<.5: o+='.'+r.choice(CLS)
            elif k<.65: o+='#'+r.choice(IDS)
            elif k<.75: o+='['+r.choice(['title','class~=x','href','align=left i'])+']'
            elif k<.85: o+=r.choice([':first-child',':last-child',':nth-child(2n+1)',':empty',':root',':only-child',':link',':hover'])
            elif d<2: o+=r.choice([':is',':not',':where',':has'])+'('+s.sels(d+1)+')'
        return o
    def sel(s,d=0):
        o=s.sel1(d)
        while s.r.random()<.3: o+=s.r.choice([' ',' > ',' + ',' ~ '])+s.sel1(d)
        return o
    def sels(s,d=0): return ', '.join(s.sel(d) for _ in range(s.r.choice([1,1,1,2,3])))
    def varval(s):
        r=s.r;k=r.random()
        if k<.3: return r.choice(C)
        if k<.6: return r.choice(L)
        if k<.8: return r.choice(['var(--%s)'%r.choice('abcd'),'var(--%s, %s)'%(r.choice('abcde'),r.choice(L+C)),'calc(var(--%s) * 2)'%r.choice('abcd'),'var(--a) var(--b)','var(--e,)'])
        if k<.9: return r.choice(WIDE)
        return r.choice(['','{a:b}','  x  y ','solid','1px/**/2px','"s"','a!b','10','3',"block"])
    def decl(s):
        r=s.r
        k=r.random()
        if k<.12: d='--'+r.choice('abcd')+':'+s.varval()
        elif k<.15: d='all:'+r.choice(WIDE)
        else:
            p=r.choice(list(KW)); v=r.choice(KW[p]); k=r.random()
            if k<.13: v=r.choice(WIDE)
            elif k<.27:
                v=r.choice(['var(--%s)'%r.choice('abcd'),'var(--%s, %s)'%(r.choice('abcde'),v),'var(--a) var(--b, %s)'%v])
            d=p+':'+(v.upper() if r.random()<.02 and 'var' not in v and '"' not in v and 'url' not in v and p!='font-family' and p!='font' else v)
        if r.random()<.12: d+=r.choice([' !important','!IMPORTANT',' ! important'])
        return d
    def decls(s): return ';'.join(s.decl() for _ in range(s.r.randint(1,5)))
    def body(s,d):
        r=s.r;o=s.decls()
        while d<3 and r.random()<.2:
            k=r.random()
            if k<.6: o+='; '+r.choice(['& '+s.sel(),'&.'+r.choice(CLS),'> '+s.sel(),s.sel()+' &',s.sel(),'&','.x, & > b'])+' {'+s.body(d+1)+'} '+(s.decls() if r.random()<.5 else '')
            elif k<.8: o+='; @media '+s.media()+'{'+s.body(d+1)+'}'
            else: o+='; @layer '+r.choice(['l1','l2','l1.m'])+'{'+s.body(d+1)+'}'
        return o
    def media(s): return s.r.choice(['screen','print','(width > 500px)','(max-width: 20em)','not all','(400px <= width <= 900px) and (hover)','(orientation: landscape)','screen, print','not (color)','(foo: 1)','(prefers-color-scheme: light)','(min-aspect-ratio: 4/3)','(resolution >= 1dppx)','(width) or (foo)','(not (width < 1px)) and (height: 600px)'])
    def rule(s,d=0):
        r=s.r;k=r.random()
        if k<.72 or d>2: return s.sels()+' {'+s.body(0)+'}\n'
        inner=''.join(s.rule(d+1) for _ in range(r.randint(1,3)))
        if k<.8: return '@media '+s.media()+' {'+inner+'}\n'
        if k<.93: return '@layer '+r.choice(['l1','l2','l3','l1.m',''])+' {'+inner+'}\n'
        if k<.96: return '@layer '+r.choice(['l3, l1','l2','l1.n, l1.m'])+';\n'
        return '@supports '+r.choice(['(display: grid)','(color: foo)','not (width: 1px)','selector(a > b)','(--x: 1)','(width: 1px) and (not (height: q))'])+' {'+inner+'}\n'
    def el(s,d):
        r=s.r;t=r.choice(TAGS);o='<'+t
        if r.random()<.6: o+=' class="'+' '.join(r.sample(CLS,r.randint(1,2)))+'"'
        if r.random()<.2: o+=' id='+r.choice(IDS)
        if r.random()<.15: o+=' '+r.choice(['title=x','href=q','bgcolor=red','color=green size=5','width=50%','dir=rtl','border=2'])
        if r.random()<.25: o+=' style="'+s.decls().replace('"',"'")+'"'
        o+='>'
        if d<5:
            for _ in range(r.choice([0,1,2,2,3])): o+=s.el(d+1) if r.random()<.75 else 't'
        return o+'</'+t+'>'
    def page(s):
        r=s.r; css=''.join(s.rule() for _ in range(r.randint(2,9)))
        return ('<!doctype html>'+'<style>'+css+'</style>'+('<style>'+s.rule()+'</style>' if r.random()<.3 else '')+'<body>'+''.join(s.el(0) for _ in range(3)))

if __name__ == "__main__":
    main()
