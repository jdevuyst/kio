#!/usr/bin/env python3
"""Exercise handbook inventory rejection paths on a small synthetic tree."""
import contextlib
import importlib.util
import io
import pathlib
import sys
import tempfile
import unittest

sys.dont_write_bytecode = True
spec = importlib.util.spec_from_file_location('handbook', pathlib.Path(__file__).with_name('handbook-inventory.py'))
handbook = importlib.util.module_from_spec(spec)
spec.loader.exec_module(handbook)


class Inventory(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory(prefix='handbook-inventory.')
        self.addCleanup(self.temp.cleanup)
        self.root = pathlib.Path(self.temp.name)
        handbook.ROOT = self.root
        self.write('kio-rs/src/codes.rs', '''problem_codes! {
            families { Type => "type-error", Type; }
            details { Literal => "literal", Type; }
            warnings { Unused => "unused"; }
        }''')
        self.write('specs/exit-codes.md', '[Reference](../docs/codes/exit-codes.md)')
        self.write('kio-rs/src/exit_code.rs', 'ExitCode::Type => 14,\nExitCode::WarningsDenied => 90,')
        for name in ('type-error', 'literal', 'unused'):
            self.write(f'docs/codes/entries/{name}.md', f'# {name}\n')
        self.write('docs/codes/README.md', '[type-error](entries/type-error.md) [literal](entries/literal.md) [unused](entries/unused.md) [exit](exit-codes.md)')
        self.write('docs/codes/exit-codes.md', '## 14. Type\n[type-error](entries/type-error.md) [literal](entries/literal.md)\n\n## 90. Warnings\n[warnings](README.md#warnings)\n')

    def write(self, name, content):
        target = self.root / name
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_text(content)

    def test_valid(self):
        with contextlib.redirect_stdout(io.StringIO()):
            handbook.check()

    def test_missing_index_and_misassigned_link(self):
        self.write('docs/codes/README.md', '[type-error](entries/type-error.md) [unused](entries/unused.md) [exit](exit-codes.md)')
        with self.assertRaisesRegex(ValueError, 'index'):
            handbook.check()
        self.setUp()
        self.write('docs/codes/exit-codes.md', '## 14. Type\n[type-error](entries/type-error.md)\n\n## 90. Warnings\n[warnings](README.md#warnings) [literal](entries/literal.md)\n')
        with self.assertRaisesRegex(ValueError, 'exit 14'):
            handbook.check()

    def test_index_link_with_the_wrong_label(self):
        path = self.root / 'docs/codes/README.md'
        path.write_text(path.read_text().replace('[literal](', '[unused]('))
        with self.assertRaisesRegex(ValueError, 'different article'):
            handbook.check()

    def test_article_with_another_keywords_title(self):
        self.write('docs/codes/entries/unused.md', '# type-error\n')
        with self.assertRaisesRegex(ValueError, 'unused.md: expected article title'):
            handbook.check()

    def test_spec_loses_numeric_reference(self):
        self.write('specs/exit-codes.md', '[Reference](../docs/codes/README.md)')
        with self.assertRaisesRegex(ValueError, 'canonical numeric reference'):
            handbook.check()

    def test_missing_status_and_extra_article(self):
        self.write('docs/codes/exit-codes.md', '## 14. Type\n[type-error](entries/type-error.md) [literal](entries/literal.md)\n')
        with self.assertRaisesRegex(ValueError, 'exit sections'):
            handbook.check()
        self.setUp()
        self.write('docs/codes/entries/extra.md', '# Extra\n')
        with self.assertRaisesRegex(ValueError, 'entry mismatch'):
            handbook.check()


if __name__ == '__main__':
    unittest.main()
