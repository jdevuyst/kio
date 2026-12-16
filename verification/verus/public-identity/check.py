"""Check the escape table and separator used in public host identities."""
from pathlib import Path
import re
import subprocess
import sys
import tempfile


def extract(source):
    # Read the entire loop and join. If the traversal or fallback changes,
    # checking only the old escape literals would miss the new behavior.
    encoder = re.findall(
        r"^pub\(crate\) fn encode_source_identity\(source: &str\) -> String \{\s*"
        r"let mut encoded = String::with_capacity\(source\.len\(\)\);\s*"
        r"for byte in source\.bytes\(\) \{\s*match byte \{\s*"
        r"""b'([_/])' => encoded\.push_str\("([a-z_]+)"\),\s*"""
        r"""b'([_/])' => encoded\.push_str\("([a-z_]+)"\),\s*"""
        r"_ => encoded\.push\(char::from\(byte\)\),\s*\}\s*\}\s*encoded\s*\}",
        source, re.MULTILINE,
    )
    host = re.findall(
        r"^pub\(crate\) fn encode_host_identity\(source: &str\) -> String \{\s*"
        r"encode_source_identity\(\s*&source\s*\.split\('/'\)\s*\.map\(host_name_core\)\s*"
        r'\.collect::<Vec<_>>\(\)\s*\.join\("/"\),\s*\)\s*\}',
        source, re.MULTILINE,
    )
    join = re.findall(
        r"^pub\(crate\) fn readable_public_identity<'a>\(\s*"
        r"components: impl IntoIterator<Item = &'a str>,\s*\) -> String \{\s*"
        r"components\s*\.into_iter\(\)\s*\.map\(encode_host_identity\)\s*"
        r'\.collect::<Vec<_>>\(\)\s*\.join\("([a-z_]+)"\)\s*\}',
        source, re.MULTILINE,
    )
    if len(encoder) != 1 or len(host) != 1 or len(join) != 1:
        raise ValueError("review the production encoding loop, path conversion and component join")
    x, first, y, second = encoder[0]
    if x == y:
        raise ValueError("expected two distinct source byte cases")
    return x, first, y, second, join[0]


def proof(template, source):
    x, first, y, second, sep = extract(source)

    def points(text):
        return "seq![" + ", ".join(str(ord(c)) for c in text) + "]"

    return (template.replace("FIRST_BYTE", str(ord(x))).replace("FIRST_ESCAPE", points(first))
            .replace("SECOND_BYTE", str(ord(y))).replace("SECOND_ESCAPE", points(second))
            .replace("SEPARATOR", points(sep)))


def main():
    here = Path(__file__).resolve().parent
    source = (here.parents[2] / "kio-rs/src/backends/public_names.rs").read_text(encoding="utf-8")
    template = (here / "identity.rs.in").read_text(encoding="utf-8")
    _, first, _, second, sep = extract(source)
    for changed in (
        source.replace("source.bytes()", "source.bytes().skip(1)"),
        source.replace(".map(host_name_core)", ".map(str::to_string)"),
        source.replace(".map(encode_host_identity)", ".map(host_name_core)"),
    ):
        try:
            extract(changed)
        except ValueError:
            continue
        sys.exit("unchecked change to the public identity traversal")

    with tempfile.TemporaryDirectory() as tmp:
        def verify(name, rust, negative=False):
            path = Path(tmp) / (name + ".rs")
            path.write_text(proof(template, rust), encoding="utf-8")
            run = subprocess.run([sys.argv[1], "--edition", "2024", "--crate-type=lib", path],
                                 text=True, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
            if negative:
                if run.returncode == 0 or "assertion failed" not in run.stdout or "assert(x == y)" not in run.stdout:
                    sys.exit(f"{name} did not fail on symbol ambiguity\n{run.stdout}")
            elif run.returncode or "3 verified, 0 errors" not in run.stdout:
                sys.exit(f"could not verify the public identity encoding\n{run.stdout}")

        verify("identity", source)
        verify("same_escape", source.replace(f'encoded.push_str("{second}")',
                                             f'encoded.push_str("{first}")'), True)
        verify("same_separator", source.replace(f'.join("{sep}")', f'.join("{first}")'), True)
    print("Public identity escapes and separator are uniquely decodable. Both collisions rejected.")


if __name__ == "__main__":
    main()
