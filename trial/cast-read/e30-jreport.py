from pathlib import Path
import re, subprocess
for case in ['any-16','Error-1','Error-4','Error-16']:
    for mode in ('debug','release'):
        for side in ('a','b'):
            p = Path(side) / case
            vir=(p/(mode+'.vir')).read_text()
            generated='\n'.join(f.read_text() for f in (p/('gen-'+mode)).rglob('*.velt'))
            classes=re.findall(r'^// .* for writeJson(?:Keyed)?<Issue\d+>',generated,re.M)
            writers=re.findall(r'^fn#.*P9generated[^ (]+__writeJson(_LA)?\(',vir,re.M)
            binary=str(p/mode)
            size=subprocess.check_output(['size','-A',binary],text=True)
            print(case,mode,side,len(classes),len(writers),re.search(r'^.text\s+(\d+)',size,re.M).group(1),Path(binary).stat().st_size)
        if case.startswith('any'):
            print('identical:', (Path('a')/case/mode).read_bytes()==(Path('b')/case/mode).read_bytes())
