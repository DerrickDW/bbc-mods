import subprocess, re, json, collections, difflib

CN = re.compile('[\u4e00-\u9fff]')
BS = chr(92)

def scan_literals(text):
    """Return list of literal content (source-escaped form) for normal/byte/c strings and raw strings."""
    out = []
    i = 0
    n = len(text)
    while i < n:
        c = text[i]
        # comments
        if c == '/' and i + 1 < n and text[i+1] == '/':
            j = text.find('\n', i)
            i = n if j < 0 else j + 1
            continue
        if c == '/' and i + 1 < n and text[i+1] == '*':
            j = text.find('*/', i + 2)
            i = n if j < 0 else j + 2
            continue
        if c == "'":
            # char literal or lifetime; try to skip a char literal
            m = re.match(r"'(?:\\.|[^'\\])'", text[i:])
            if m:
                i += m.end()
                continue
            i += 1
            continue
        if c == 'r' and i + 1 < n and (text[i+1] == '"' or text[i+1] == '#'):
            j = i + 1
            hashes = 0
            while j < n and text[j] == '#':
                hashes += 1
                j += 1
            if j < n and text[j] == '"':
                close = '"' + '#' * hashes
                end = text.find(close, j + 1)
                if end >= 0:
                    out.append(('raw', text[j+1:end]))
                    i = end + len(close)
                    continue
        if c in 'bc' and i + 1 < n and text[i+1] == '"' and not (i > 0 and (text[i-1].isalnum() or text[i-1] == '_')):
            k = i + 2
            buf = []
            while k < n:
                if text[k] == BS:
                    buf.append(text[k]); buf.append(text[k+1] if k + 1 < n else '')
                    k += 2
                    continue
                if text[k] == '"':
                    break
                buf.append(text[k]); k += 1
            out.append(('str', ''.join(buf)))
            i = k + 1
            continue
        if c == '"' and not (i > 0 and (text[i-1] == 'c' or text[i-1] == 'b' or text[i-1] == 'r')):
            k = i + 1
            buf = []
            while k < n:
                if text[k] == BS:
                    buf.append(text[k]); buf.append(text[k+1] if k + 1 < n else '')
                    k += 2
                    continue
                if text[k] == '"':
                    break
                buf.append(text[k]); k += 1
            out.append(('str', ''.join(buf)))
            i = k + 1
            continue
        i += 1
    return out

def unescape(raw):
    """Convert Rust source-escaped content to actual string."""
    out = []
    i = 0
    n = len(raw)
    while i < n:
        c = raw[i]
        if c != BS:
            out.append(c); i += 1; continue
        i += 1
        if i >= n: break
        e = raw[i]
        if e == 'n': out.append('\n'); i += 1
        elif e == 'r': out.append('\r'); i += 1
        elif e == 't': out.append('\t'); i += 1
        elif e == '0': out.append('\0'); i += 1
        elif e == BS: out.append(BS); i += 1
        elif e == '"': out.append('"'); i += 1
        elif e == "'": out.append("'"); i += 1
        elif e == '\n':
            i += 1
            while i < n and raw[i] in ' \t': i += 1
        elif e == 'x':
            out.append(chr(int(raw[i+1:i+3], 16))); i += 3
        elif e == 'u':
            m = re.match(r'\{([0-9a-fA-F_]+)\}', raw[i+1:])
            if m:
                out.append(chr(int(m.group(1).replace('_', ''), 16)))
                i += 1 + m.end()
            else:
                i += 1
        else:
            out.append(e); i += 1
    return ''.join(out)

def esc(s):
    out = []
    for ch in s:
        if ch == BS: out.append(BS + BS)
        elif ch == '"': out.append(BS + '"')
        elif ch == '\n': out.append(BS + 'n')
        elif ch == '\r': out.append(BS + 'r')
        elif ch == '\t': out.append(BS + 't')
        elif ch == '\0': out.append(BS + '0')
        elif ord(ch) < 0x20: out.append(BS + 'u{%x}' % ord(ch))
        else: out.append(ch)
    return '"' + ''.join(out) + '"'

import os
BASE = os.environ.get('GENLANG_BASE', 'HEAD')
files = subprocess.run(['git', 'diff', '--name-only', BASE], capture_output=True, text=True, encoding='utf-8').stdout.split()
cnt = collections.Counter()
all_new_zh = {}
for f in files:
    if not f.endswith('.rs'):
        continue
    old = subprocess.run(['git', 'show', BASE + ':' + f], capture_output=True, text=True, encoding='utf-8', errors='ignore').stdout
    new = open(f, encoding='utf-8', errors='ignore').read()
    a = scan_literals(old)
    b = scan_literals(new)
    a_vals = [unescape(v) if k == 'str' else v for k, v in a]
    b_vals = [unescape(v) if k == 'str' else v for k, v in b]
    sm = difflib.SequenceMatcher(None, a_vals, b_vals, autojunk=False)
    paired_new = set()
    for tag, i1, i2, j1, j2 in sm.get_opcodes():
        if tag == 'replace' and (i2 - i1) == (j2 - j1):
            for k in range(i2 - i1):
                en = a_vals[i1 + k]
                zh = b_vals[j1 + k]
                if en != zh and CN.search(zh):
                    cnt[(zh, en)] += 1
                    paired_new.add(zh)
                    # verify roundtrip via esc/unescape
    for v in b_vals:
        if CN.search(v):
            all_new_zh.setdefault(v, 0)
            all_new_zh[v] += 1

by_zh = collections.defaultdict(list)
for (zh, en), c in cnt.items():
    by_zh[zh].append((c, en))
exact = {}
tmpl = {}
for zh, lst in by_zh.items():
    lst.sort(reverse=True)
    en = lst[0][1]
    if '{' in zh and '}' in zh:
        tmpl[zh] = en
    else:
        exact[zh] = en

uncovered = [z for z in all_new_zh if z not in exact and z not in tmpl]
print('pairs:', len(cnt), 'exact:', len(exact), 'templates:', len(tmpl))
print('unique zh literals in new files:', len(all_new_zh), 'uncovered:', len(uncovered))
for z in uncovered[:40]:
    print('  UNCOVERED:', repr(z)[:120], all_new_zh[z])

lines = ['//! Auto-generated ZH -> EN lookup table (from the original English source).',
         '//! Generated by _genlang.py; do not edit by hand.',
         '',
         'pub static ZH_EN: &[(&str, &str)] = &[']
for zh in sorted(exact):
    lines.append('    (%s, %s),' % (esc(zh), esc(exact[zh])))
lines.append('];')
lines.append('')
lines.append('/// Templates with `{...}` placeholders (Chinese template -> English template).')
lines.append('pub static ZH_EN_TEMPLATES: &[(&str, &str)] = &[')
for zh in sorted(tmpl):
    lines.append('    (%s, %s),' % (esc(zh), esc(tmpl[zh])))
lines.append('];')
lines.append('')
open('src/lang_table.rs', 'w', encoding='utf-8', newline='\n').write('\n'.join(lines))

bad = 0
for zh, en in tmpl.items():
    a = re.findall(r'\{[^}]*\}', zh)
    b = re.findall(r'\{[^}]*\}', en)
    if len(a) != len(b):
        bad += 1
print('placeholder count mismatches:', bad)
