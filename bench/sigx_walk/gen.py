import re
S=open('w0.ts').read()
def sec(s,name,new):
    a=s.index('//@'+name+'\n'); b=s.index('//@end'+name+'\n'); return s[:a]+'//@'+name+'\n'+new+s[b:]
def get(s,name):
    a=s.index('//@'+name+'\n')+len(name)+4; return s[a:s.index('//@end'+name+'\n')]
def rep(s,*prs):
    for a,b in prs:
        assert a in s,a
        s=s.replace(a,b)
    return s
R='Record<string, any>'
# (a) the shape of the props is written; their values stay any
FA='interface Props { class?: any; id?: any; href?: any; title?: any; style?: any; row?: any; rows?: any; depth?: any; branching?: any; key?: any; ref?: any; slots?: any; $models?: any; slot?: any; children?: any }\n'
def typed(s,decl=FA):
    s=rep(s,('// ---- jsx-runtime.ts\n','// ---- jsx-runtime.ts\n'+decl),(f'    props: {R};\n    key: string','    props: Props;\n    key: string'),
      ('interface JSXProps { children?: JSXChildren; [key: string]: any }','type JSXProps = Props;'),(f'const EMPTY_PROPS: {R} = {{}}','const EMPTY_PROPS: Props = {}'))
    s=sec(s,'jsx',rep(get(s,'jsx'),(f'componentProps: {R}','componentProps: Props')))if f'componentProps: {R}' in s else s
    s=s.replace('    const { children, ...rest } = (props || {});\n','    const rest: Props = props ? { ...props } : {};\n    const children = rest.children;\n    delete rest.children;\n')
    s=sec(s,'accessor',get(s,'accessor').replace(R,'Props'))
    sp=get(s,'split')
    sp=sp.replace(f'initialProps: {R}','initialProps: Props').replace(f'propsWithModels: {R}','propsWithModels: Props').replace('if (isModel(modelValue)) propsWithModels[modelKey] = modelValue;','if (isModel(modelValue)) throw new Error("model");')
    s=sec(s,'split',sp)
    s=sec(s,'opentag',rep(get(s,'opentag'),('allProps[key]','(allProps as any)[key]')))
    return s
# (c) the props an element or component is given are kept, not copied
def nocopy(s):
    j=get(s,'jsx')
    a=j.index('        const componentProps'); b=j.index('        return {',a)
    j=j[:a]+'        const componentProps = props || EMPTY_PROPS;\n'+j[b:]
    a=j.index('    const { children, ...rest }') if '    const { children, ...rest }' in j else j.index('    const rest: Props'); b=j.index('    return {',a)
    j=j[:a]+'    const rest = props || EMPTY_PROPS;\n'+j[b:]
    j=rep(j,('props: hasProps ? rest : EMPTY_PROPS','props: rest'),('normalizeChildren(children)','normalizeChildren(rest.children)'))
    s=sec(s,'jsx',j)
    sp=get(s,'split')
    sp=re.sub(r'    const \{ children, slots.*?\n','    const children = initialProps.children, slotsFromProps = initialProps.slots, modelsData = initialProps.$models, forwardedRef = initialProps.ref;\n',sp)
    sp=re.sub(r'(const propsWithModels: [^=]+) = \{ \.\.\.propsData \};',r'\1 = initialProps;',sp)
    return sec(s,'split',sp)
# (d) host elements become markup in jsx() itself: only components stay nodes
D='''    if (typeof type === 'string') return element(type, props);
'''
EL='''// A host element as markup: strings, and the components between them (sigx's own `Template` node).
function element(tag: string, props: JSXProps | null): VNode {
    let cur = '<' + tag;
    const strings: string[] = [];
    const slots: VNode[] = [];
    if (props) {
        for (const key in props) {
            if (key === 'children') continue;
            cur += renderAttr(key, KEYED);
        }
    }
    cur += '>';
    let text = false;
    const add = (c: any): void => {
        if (typeof c === 'string' || typeof c === 'number') {
            if (text) cur += '<!--t-->';
            cur += escapeHtml(typeof c === 'string' ? c : String(c));
            text = true;
        } else if (c == null || c === false || c === true) {
            cur += '<!---->';
            text = false;
        } else if (Array.isArray(c)) {
            for (const x of c) add(x);
        } else {
            const v = c as VNode;
            if (v.type === Template) {
                const inner = v.strings!;
                cur += inner[0];
                for (let i = 0; i < v.children.length; i++) { strings.push(cur); slots.push(v.children[i]); cur = inner[i + 1]; }
            } else { strings.push(cur); slots.push(v); cur = ''; }
            text = false;
        }
    };
    const children: any = props ? props.children : null;
    if (children != null && children !== false && children !== true) add(children);
    cur += '</' + tag + '>';
    strings.push(cur);
    return { type: Template, props: EMPTY_PROPS, key: null, children: slots, dom: null, strings, [VNODE]: true } as VNode;
}
'''
def notree(s,keyed='props[key]'):
    j=get(s,'jsx')
    j=rep(j,("    if (needsModelProcessing) throw new Error(\"model\");\n","    if (needsModelProcessing) throw new Error(\"model\");\n"+D))
    return sec(s,'jsx',EL.replace('KEYED',keyed)+j)
# the context: only what a setup function here reads, and no proxy over the props
def lean(s,proxy=False):
    st=get(s,'state')
    a=st.index('    const ssrHelper'); b=st.index('    return { componentName',a)
    acc='createPropsAccessor(propsData)' if proxy else 'propsData'
    st=st[:a]+f'    const componentCtx: SetupContext = {{ props: {acc}, slots, parent: parentCtx }};\n    const ownPropsKept = true;\n'+st[b:]
    s=sec(s,'state',st)
    a=s.index('interface SetupContext {'); b=s.index('}\n',a)+2
    return s[:a]+'interface SetupContext { props: any; slots: Record<string, any>; parent: SetupContext | null }\n'+s[b:]
def noproxy(s): return sec(s,'state',rep(get(s,'state'),('createPropsAccessor(propsData)','propsData')))
# (b) values typed too
FB='interface Props { class?: string; id?: string; href?: string; title?: string; style?: { color: string }; row?: TableRow; rows?: TableRow[]; depth?: number; branching?: number; key?: string; ref?: string; slots?: Record<string, any>; $models?: Record<string, any>; slot?: string; children?: any }\n'
out={'w0':S,'wa':typed(S),'wb':typed(S,FB),'wc':nocopy(S),'wd':notree(S),
 'wp':noproxy(S),'we':lean(S,True)}
out['wac']=nocopy(typed(S)); out['wacp']=noproxy(out['wac']); out['wace']=lean(out['wac'])
out['wcd']=nocopy(notree(S)); out['wcde']=lean(out['wcd']); out['wce']=lean(nocopy(S))
out['wbcde']=lean(nocopy(notree(typed(S,FB),'(props as any)[key]')))
out['wacde']=lean(nocopy(notree(typed(S),'(props as any)[key]')))
for k,v in out.items():
    if k!='w0': open(k+'.ts','w').write(v)
print(' '.join(out))
