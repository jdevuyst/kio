"""Read dispatch and callback arguments from packages built by the compiler."""
import re

from host_packages import build_hosts, check_readers, java_ir, python_ir, require, rust_carrier


def program(n, rotate):
    args = ", ".join(f"h{i}: A -> A" for i in range(1, n + 1))
    domain = " | ".join(["A"] * n)

    def arm(i):
        handler = i % n + 1 if rotate else i
        return f".(p{i}) {{ h{handler}(p{i}) }}"

    rest = arm(n)
    for i in range(n - 1, 0, -1):
        value = "input" if i == 1 else f"r{i}"
        call = f"__either__({value}, {arm(i)}, {rest})"
        rest = f".(r{i}) {{ {call} }}" if i > 1 else call
    return ("mod api;\nimport __intrinsics__;\n"
            f"pub fn choose[A](input: {domain}, {args}) -> A {{ {rest} }}\n")


def vector(ir, n):
    function = ir["choose"]
    args = ["input", *(f"h{i}" for i in range(1, n + 1))]
    require(function["sig"]["stages"][-1]["params"] == args, "serialized parameters")
    match = function["body"]["EnrichedMatch"]
    require(match["scrutinee"] == {"LowBoundRef": {"name": "input"}}, "serialized input")
    rows = []
    for arm in match["arms"]:
        param = arm["param"]
        call = arm["body"]["LowClosureCall"]
        require(call["args"] == [{"LowBoundRef": {"name": param}}] and not call["type_args"], arm)
        require(re.fullmatch(r"p\d+", param) and re.fullmatch(r"h\d+", call["name"]), arm)
        rows.append(f"{param[1:]},{call['name'][1:]}")
    return rows


# Consume a complete dispatch, including each use of the payload. Recover
# the called parameter from the code without consulting the source order.
def table(text, start, header_pattern, arm_pattern, end):
    require(text.count(start) == 1, start)
    rest = text.split(start)[1]
    header = re.match(r"(\d+)" + header_pattern, rest)
    require(header, rest[:200])
    pos = header.end()
    rows = [header[1]]
    pattern = re.compile(arm_pattern)
    while arm := pattern.match(rest, pos):
        rows.append(",".join(arm.group(key) for key in ("index", "param", "handler")))
        pos = arm.end()
    require(rest.startswith(end, pos), rest[pos:pos + 250])
    return rows


def javascript(text, n):
    params = "".join(f"const {v} = __kioDomain._0; __kioDomain = __kioDomain._1; "
                     for v in ["input", *(f"h{i}" for i in range(1, n))])
    return table(text,
                 "const choose = __kioPoly(() => (__kioDomain => { " + params +
                 f"const h{n} = __kioDomain; return (() => {{ const __sum = __kioSumPayload(input, ",
                 r"\); switch \(__sum\[0\]\) \{ ",
                 r"case (?P<index>\d+): return \(\(p(?P<param>\d+)\) => "
                 r"\(h(?P<handler>\d+)\)\(p(?P=param)\)\)\(__sum\[1\]\); ",
                 'default: throw new Error("sum payload out of bounds"); } })(); }));')


def rust(text, n, shared):
    ty = rust_carrier(shared)
    params = ", ".join(f"{v}: {ty}" for v in ["input", *(f"h{i}" for i in range(1, n + 1))])
    return table(text,
                 f"move |{params}| -> {ty} {{ {{ let __m: {ty} = input.clone(); "
                 "let (__variant, __payload) = crate::__kio_runtime::sum_payload(__m, ",
                 r"\); match __variant \{ ",
                 r"(?P<index>\d+) => \{ let p(?P<param>\d+): " + re.escape(ty) +
                 r" = __payload\.clone\(\); crate::__kio_runtime::call_unary\("
                 r"h(?P<handler>\d+)\.clone\(\), p(?P=param)\.clone\(\)\) \}, ",
                 '_ => unreachable!("kio erased body: invalid sum variant") } } }); '
                 'crate::__kio_runtime::as_any(__f) } }')


def swift(text, n):
    params = "".join(f"let k_{v}: Any = kioProductSlot(__kio_domain1, {i}, {n + 1}); _ = k_{v}; "
                     for i, v in enumerate(["input", *(f"h{i}" for i in range(1, n + 1))]))
    return table(text,
                 "construct { __kio_domain1 in " + params + "return { () -> Any in let __m = k_input; "
                 "let (__variant, __payload) = kioSumPayload(__m, ",
                 r"\); switch __variant \{ ",
                 r"case (?P<index>\d+): let k_p(?P<param>\d+) = __payload; _ = k_p(?P=param); "
                 r"return \{ \(\) -> Any in let __kioCallee: Any = k_h(?P<handler>\d+); "
                 r"let __kioArgument: Any = __kioProduct\(\[k_p(?P=param)\], \[__kio_binder0\]\); "
                 r"return __kioChecked\(Self\.__kioRecipe_api_2\(__kio_binder0\), "
                 r"as: \(any __KioFunctionWitness\)\.self\)\.invoke\(__kioCallee, __kioArgument\) \}\(\); ",
                 'default: Swift::fatalError("kio erased body: invalid sum variant") } }() } }')


def go(text, n):
    params = ", ".join(["k_input_0 any", *(f"k_h{i}_{i} any" for i in range(1, n + 1))])
    result, src, tag, payload = n + 1, n + 2, n + 3, n + 4
    return table(" ".join(text.split()),
                 f"func (pkg *Package) mod_api_choose() any {{ return any(func({params}) any {{ "
                 f"var __kio_v{result} any var __kio_v{src} any __kio_v{src} = k_input_0 "
                 f"__kio_variant{tag}, __kio_payload{payload} := kioSumPayload(pkg.host, __kio_v{src}, ",
                 rf"\) switch __kio_variant{tag} \{{ ",
                 r"case (?P<index>\d+): (?P<local>k_p(?P<param>\d+)_\d+) := "
                 rf"__kio_payload{payload} _ = (?P=local) var (?P<tmp>__kio_v(?!{result} )\d+) any "
                 rf"(?P=tmp) = (?P=local) __kio_v{result} = kioDeferredBodyValue\(pkg.host, "
                 r"k_h(?P<handler>\d+)_(?P=handler)\)\.\(func\(any\) any\)\((?P=tmp)\) ",
                 'default: panic("kio erased body: invalid sum variant") } return '
                 f'__kio_v{result} }}) }}')


def check_shadow(text, n):
    # The call can receive the right payload, yet store its result in a
    # shadowing local. Make the first Go arm do precisely that.
    temporary, = re.findall(r"case 0:\s+k_p1_\d+ := __kio_payload\d+\s+_ = k_p1_\d+\s+var (__kio_v\d+) any", text)
    shadow, uses = re.subn(rf"\b{temporary}\b", f"__kio_v{n + 1}", text)
    require(uses == 3, f"expected a declaration, write and read of {temporary}")
    require(shadow != text, "Go temporary already shadows result")
    try:
        go(shadow, 3)
    except ValueError:
        return
    raise ValueError("Go case variable hid the outer result")


def haskell(text, n):
    params = " ".join(f"k_h{i}" for i in range(1, n + 1))
    start = "__api__choose _pkg @t_a k_input " + params + r" = (kioEval k_input $ \__m0 -> "
    require(text.count(start) == 1, start)
    value = text.split(start)[1].splitlines()[0]
    invoke = r"\(\(\(kioEval k_p(\d+) \$ \\(__m\d+) -> k_h(\d+) \2\)\)\)"
    left = re.compile(r"\(case \((?:__m0|__r)\) of \{ Left k_p\d+ -> " + invoke + r"; Right __r -> \(")
    rows = []
    pos = 0
    while arm := left.match(value, pos):
        src = "__r" if rows else "__m0"
        require(arm[0].startswith(f"(case ({src}) of {{ Left k_p{arm[1]} -> "), arm[0])
        rows.append(f"{arm[1]},{arm[3]}")
        pos = arm.end()
    last = re.match(r"\(let \{ k_p\d+ = __r \} in k_p\d+ `seq` " + invoke, value[pos:])
    require(last and last[0].startswith(f"(let {{ k_p{last[1]} = __r }} in k_p{last[1]} `seq` "), value)
    require(value[pos + last.end():] == ")" + ") })" * len(rows) + ")", value)
    return rows + [f"{last[1]},{last[3]}"]


def read(root, n):
    def text(name):
        return (root / name).read_text(encoding="utf-8")

    for target in ("js", "ts"):
        yield target, javascript(text(f"{target}/probe.js"), n)
    yield "python", vector(python_ir(text("python/src/probe/__init__.py"))[0], n)
    java, _ = java_ir(text("java/probe/Probe.java"), text("java/probe/KioRuntime.java"))
    yield "java", vector(java, n)
    yield "go", go(text("go/pkg.go"), n)
    yield "rust", rust(text("rust/src/lib.rs"), n, False)
    yield "rust-shared", rust(text("rust-shared/src/lib.rs"), n, True)
    yield "swift", swift(text("swift/pkg.swift"), n)
    yield "haskell", haskell(text("haskell/Probe/Internal/Core.hs"), n)


def packages(work, kio):
    for n in (2, 3, 5, 11, 17):
        for rotate in (False, True):
            package = work / f"choice-{n}-{int(rotate)}"
            out = build_hosts(package, kio, program(n, rotate))
            rows = list(read(out, n))
            check_readers(kio, package.name, (name for name, _ in rows))
            for language, pieces in rows:
                yield n, language, pieces
            if n == 3 and not rotate:
                check_shadow((out / "go/pkg.go").read_text(encoding="utf-8"), n)
