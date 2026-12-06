#!/usr/bin/env python3
"""Derive expected.json from the vendored Lean sources (lean/*.lean).

The expectations come from the Lean side, never from rnav's own output: every
`@[leanto]` / `@[leanto private]` declaration (structure, inductive, def) of
each module, with structure fields and inductive constructors (and their
named arguments). `@[leanto private]` defs nothing uses are left out, as
leanto does not generate them. tests/leanto.rs maps these Lean names to each language's
naming convention.

Run from this directory:  python3 -I gen_expected.py > expected.json
"""
import json
import os
import re
import sys

DECL = re.compile(r'^@\[leanto( private)?\]\s+(private\s+)?(def|structure|inductive)\s+([A-Za-z_][\w.]*)')


def strip_comments(text):
    # Drop /- ... -/ blocks (nesting) and -- line comments, keeping line count.
    out, i, depth = [], 0, 0
    while i < len(text):
        if text.startswith('/-', i):
            depth += 1
            i += 2
            continue
        if depth and text.startswith('-/', i):
            depth -= 1
            i += 2
            continue
        c = text[i]
        if depth:
            if c == '\n':
                out.append(c)
            i += 1
            continue
        if text.startswith('--', i):
            j = text.find('\n', i)
            i = len(text) if j < 0 else j
            continue
        out.append(c)
        i += 1
    return ''.join(out)


def binder_names(s):
    """Names bound by top-level (a b : T) groups in s."""
    names, depth, start = [], 0, None
    for i, c in enumerate(s):
        if c == '(':
            if depth == 0:
                start = i + 1
            depth += 1
        elif c == ')':
            depth -= 1
            if depth == 0 and start is not None:
                group = s[start:i]
                if ':' in group:
                    names += group.split(':', 1)[0].split()
    return names


def parse(path):
    lines = strip_comments(open(path, encoding='utf-8').read()).split('\n')
    types, funcs = [], []
    i = 0
    while i < len(lines):
        m = DECL.match(lines[i])
        if not m:
            i += 1
            continue
        private = bool(m.group(1))        # @[leanto private]: emitted, not exported
        lean_private = bool(m.group(2))   # Lean `private def`: name is mangled
        kind, name = m.group(3), m.group(4)
        if kind == 'def':
            funcs.append({'name': name, 'private': private, 'lean_private': lean_private})
            i += 1
            continue
        # Body: following indented lines.
        body = []
        rest = lines[i][m.end():]
        i += 1
        while i < len(lines) and (lines[i].startswith(' ') or lines[i].strip() == '') and not DECL.match(lines[i]):
            if lines[i].strip() == '':
                j = i
                while j < len(lines) and lines[j].strip() == '':
                    j += 1
                if j == len(lines) or not lines[j].startswith(' '):
                    break
            body.append(lines[i])
            i += 1
        t = {'name': name, 'kind': kind}
        if kind == 'structure':
            fields = []
            for b in body:
                fm = re.match(r'^  ([A-Za-z_][\w ]*?)\s*:', b)
                if fm and not b.strip().startswith('deriving'):
                    fields += fm.group(1).split()
            t['fields'] = fields
        else:
            text = rest + '\n' + '\n'.join(b for b in body if not b.strip().startswith('deriving'))
            ctors = []
            for part in text.split('|')[1:]:
                cm = re.match(r'\s*([A-Za-z_]\w*)', part)
                if cm:
                    ctors.append({'name': cm.group(1), 'args': binder_names(part)})
            t['ctors'] = ctors
            t['enum'] = all(not c['args'] for c in ctors)
        types.append(t)
    # leanto generates an `@[leanto private]` def only when something reaches
    # it; approximate reachability by a use of its name elsewhere in the module.
    text = '\n'.join(lines)
    def used(f):
        last = f['name'].split('.')[-1]
        return len(re.findall(r'(?<![\w.])' + re.escape(last) + r'(?!\w)', text)) > 1
    funcs = [f for f in funcs if not f['private'] or used(f)]
    return {'types': types, 'functions': funcs}


def main():
    here = os.path.dirname(os.path.abspath(__file__))
    d = os.path.join(here, 'lean')
    out = {}
    for f in sorted(os.listdir(d)):
        if f.endswith('.lean'):
            out[f[:-5]] = parse(os.path.join(d, f))
    json.dump(out, sys.stdout, indent=1, sort_keys=True)
    sys.stdout.write('\n')


if __name__ == '__main__':
    main()
