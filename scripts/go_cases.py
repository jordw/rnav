"""Deterministic Go migrations on pinned upstream files plus generated consumers."""
import json
import os
import subprocess
from pathlib import Path

REPOS = Path(__file__).parent / "eval/repos.json"
PIN = next(r["commit"] for r in json.loads(REPOS.read_text()) if r["name"] == "kubernetes")
CACHE = Path(os.getenv("RNAV_EVAL_CORPUS", "~/.cache/rnav-eval-corpus")).expanduser() / "kubernetes"
SOURCES = {
    "model/time.go": "vendor/github.com/prometheus/common/model/time.go",
    "types/id.go": "vendor/go.etcd.io/etcd/client/pkg/v3/types/id.go",
    "duration/duration.go": "staging/src/k8s.io/apimachinery/pkg/util/duration/duration.go",
    "duration/duration_test.go": "staging/src/k8s.io/apimachinery/pkg/util/duration/duration_test.go",
}
TASKS = {
    "signature": "In types/id.go add base int after s string to IDFromString. Pass base instead of 16 to strconv.ParseUint. Update all callers to pass 16 explicitly, keeping behavior.",
    "aliases": "Rename IDFromString in types/id.go to ParseID including its doc comment. Update every call through import sample/types, including aliases. Leave the local decoder's IDFromString alone.",
    "receiver": "In app replace the first argument of primary.Add calls with 50000000. Preserve all secondary.Add calls and all other code.",
    "package": "Rename the helper stamp and every caller in package app to eventStamp. Leave app/legacy, a separate package, untouched.",
    "context": "In app propagate the ctx parameter to render. Add ctx context.Context as the first parameter of render in service.go and pass ctx first at every call. Keep render's body unchanged.",
    "remove": "Remove the obsolete verbose bool parameter from formatAge in app/service.go and its corresponding argument at every call. Keep the implementation and all existing first arguments unchanged.",
    "interface": "Rename the Formatter interface method Text to Format in app. Update all implementations and calls, leaving the unrelated raw.Text calls and type alone.",
    "selective": "In the immediate app package only, change the first argument to TimeFromUnix calls imported from sample/model to 60. Leave app/legacy, local clock methods and other imports unchanged.",
}


def cases():
    base = {"go.mod": "module sample\n\ngo 1.22\n"}
    for dest, src in SOURCES.items():
        base[dest] = subprocess.check_output(["git", "-C", CACHE, "show", PIN + ":" + src]).decode()
    for task, prompt in TASKS.items():
        before = dict(base)
        after = dict(base)
        tests = ["package app", 'import ("testing"; "context")' if task == "context" else 'import "testing"', "func TestMigration(t *testing.T) {"]
        def pair(path, old, new):
            before[path] = old
            after[path] = new
        def service(old, new):
            pair("app/service.go", "package app\n" + old, "package app\n" + new)
        if task in ("signature", "aliases"):
            src = base["types/id.go"]
            after["types/id.go"] = (src.replace("IDFromString(s string)", "IDFromString(s string, base int)").replace("ParseUint(s, 16,", "ParseUint(s, base,") if task == "signature" else src.replace("IDFromString", "ParseID"))
            if task == "aliases":
                before["app/local.go"] = after["app/local.go"] = """package app
type decoder struct{}
func (decoder) IDFromString(s string) string {return s}
var raw = decoder{}
var ignored = raw.IDFromString("x")
"""
        if task == "receiver":
            before["app/clock.go"] = after["app/clock.go"] = 'package app\nimport "sample/model"\nvar primary,secondary model.Time\n'
        if task == "package":
            service('import "sample/model"\nfunc stamp(n int64) int64 {return model.TimeFromUnix(n).Unix()}\n',
                    'import "sample/model"\nfunc eventStamp(n int64) int64 {return model.TimeFromUnix(n).Unix()}\n')
            before["app/legacy/legacy.go"] = after["app/legacy/legacy.go"] = "package legacy\nfunc stamp(n int64) int64 {return n}\nvar t=stamp(1)\n"
        if task == "context":
            old = 'import ("context"; "sample/duration"; "time")\nvar _ context.Context\nfunc render(d time.Duration) string {return duration.HumanDuration(d)}\n'
            service(old,old.replace("render(d ", "render(ctx context.Context, d "))
        if task == "remove":
            old = 'import ("sample/duration"; "time")\nfunc formatAge(d time.Duration, verbose bool) string {return duration.ShortHumanDuration(d)}\n'
            service(old,old.replace(", verbose bool",""))
        if task == "interface":
            service("type Formatter interface {Text() string}\n","type Formatter interface {Format() string}\n")
            before["app/raw.go"] = after["app/raw.go"] = 'package app\ntype raw struct{}\nfunc (raw) Text() string {return "!"}\n'
        if task == "selective":
            before["app/legacy/legacy.go"] = after["app/legacy/legacy.go"] = 'package legacy\nimport "sample/model"\nvar t=model.TimeFromUnix(5)\n'
            before["app/local.go"] = after["app/local.go"] = 'package app\ntype clock struct{}\nfunc (clock) TimeFromUnix(n int64) int64 {return n}\nvar local clock\n'
        for i in range(1,17):
            prefix="package app\n"
            fn=f"Read{i}"
            call=fn+"()"
            if task in ("signature","aliases"):
                alias=["types","ids","api"][i%3]
                prefix+=f'import {alias} "sample/types"\n'
                old=f'func {fn}() uint64 {{v,_:={alias}.IDFromString("{i:x}");return uint64(v)}}\n'
                new=old.replace('")','", 16)') if task=="signature" else old.replace("IDFromString","ParseID")
                expected=str(i)
            elif task=="receiver":
                old=f'func {fn}() int64 {{return primary.Add({i}).UnixNano()+secondary.Add({i}).UnixNano()}}\n'
                old=old.replace(f"({i})",f"({i}000000)")
                new=old.replace(f"primary.Add({i}000000)","primary.Add(50000000)")
                expected=str((50+i)*1000000)
            elif task=="package":
                old=f'func {fn}() int64 {{return stamp({i})}}\n'
                new=old.replace("stamp","eventStamp")
                expected=str(i)
            elif task=="context":
                prefix+='import ("context"; "time")\n'
                old=f'func {fn}(ctx context.Context) string {{return render(time.Duration({i})*time.Second)}}\n'
                new=old.replace("render(","render(ctx, ")
                call=fn+"(context.Background())"
                expected=f'"{i}s"'
            elif task=="remove":
                prefix+='import "time"\n'
                flag="true" if i%2 else "false"
                old=f'func {fn}() string {{return formatAge(time.Duration({i})*time.Second, {flag})}}\n'
                new=old.replace(", "+flag,"")
                expected=f'"{i}s"'
            elif task=="interface":
                prefix+='import "sample/types"\n'
                old=f'type adapter{i} struct{{}}\nfunc (adapter{i}) Text() string {{return types.ID({i}).String()}}\nfunc {fn}() string {{var f Formatter=adapter{i}{{}};return f.Text()+raw{{}}.Text()}}\n'
                new=old.replace(") Text()",") Format()").replace("f.Text()","f.Format()")
                expected=f'"{i:x}!"'
            else:
                alias=["model","prom","m"][i%3]
                prefix+=f'import {alias} "sample/model"\n'
                old=f'func {fn}() int64 {{return {alias}.TimeFromUnix({i}).Unix()+local.TimeFromUnix({i})}}\n'
                new=old.replace(f'{alias}.TimeFromUnix({i})',f'{alias}.TimeFromUnix(60)')
                expected=str(60+i)
            pair(f"app/consumer_{i:02}.go",prefix+old,prefix+new)
            tests.append(f'if got:={call};got!={expected} {{t.Errorf("{fn} got %v",got)}}')
        tests.append("}")
        contracts = {
            "signature": ('"sample/types"', 'var _ func(string, int) (types.ID, error) = types.IDFromString'),
            "aliases": ('"sample/types"', 'var _ func(string) (types.ID, error) = types.ParseID'),
            "package": ('', 'var _ func(int64) int64 = eventStamp'),
            "context": ('"time"', 'var _ func(context.Context, time.Duration) string = render'),
            "remove": ('"time"', 'var _ func(time.Duration) string = formatAge'),
            "interface": ('', 'var _ func(Formatter) string = Formatter.Format'),
        }
        if task in contracts:
            imp, check = contracts[task]
            if imp:
                tests.insert(2, "import " + imp)
            tests.append(check)
        yield task, prompt, before, after, "\n".join(tests) + "\n"
