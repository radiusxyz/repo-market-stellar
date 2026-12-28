"""Offline regression checks for the browser inventory and generated slots."""
import json
from pathlib import Path
import sys
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import browser_docs as docs


class BrowserDocs(unittest.TestCase):
    def setUp(self):
        temp = TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.page = self.root / 'docs' / docs.PAGE
        self.page.parent.mkdir(parents=True)
        self.page.write_text((docs.ROOT / 'docs' / docs.PAGE).read_text())
        self.book = self.root / docs.BOOK
        self.book.parent.mkdir(parents=True)
        self.book.write_bytes((docs.ROOT / docs.BOOK).read_bytes())
        self.data = dict(packages=[], tests=[], diagrams=2, digest='current')

    def test_inventory_detects_new_clients_and_tests(self):
        (self.root / 'Cargo.toml').write_text('[workspace]\nmembers=["contracts/*","tests/integration"]\n')
        for path, source in [
            ('contracts/loan', '''#[contract]
pub struct Loan;
// FakeClient::new()
fn open() { MarketClient::new(); }'''),
            ('tests/integration', '''// #[test] fn old() {}
#[test]
fn new_case() {}''')
        ]:
            folder = self.root / path
            (folder / 'src').mkdir(parents=True)
            (folder / 'Cargo.toml').write_text(f'[package]\nname="{folder.name}"\nversion="0.1.0"\n')
            (folder / 'src/lib.rs').write_text(source)
        rows, tests = docs.inventory(self.root)
        self.assertEqual(rows[0]['name'], 'Loan')
        self.assertEqual(rows[0]['calls'], {'MarketClient': ['RepoMarket', 'contracts/loan/src/lib.rs', 4]})
        self.assertEqual(tests, [['tests/integration/src/lib.rs', 2, 'new_case']])

    def test_address_update_and_invalid_inputs(self):
        book = json.loads(self.book.read_text())
        ids = book['contracts']
        ids['repo_router'], ids['market_factory'] = ids['market_factory'], ids['repo_router']
        self.book.write_text(json.dumps(book))
        result = docs.book_slots(self.page.read_text(), 'integration', docs.address_book(self.book))
        self.assertIn('<!-- AUTO integration-repo_router -->'+ids['repo_router'][:4], result)
        self.assertIn('<dt>RepoRouter</dt><dd>'+ids['repo_router'], result)
        for change in ({'ready': False}, {'network': 'mainnet'}, {'networkId': 'mismatch'},
                       {'contracts': {**ids, 'repo_router': 'bad-id'}}):
            self.book.write_text(json.dumps({**book, **change}))
            with self.assertRaises(ValueError):
                docs.address_book(self.book)

    def test_offline_evidence_staleness_and_escaping(self):
        evidence = dict(passed=7, failed=0, verified='current', suites=[['</div><script>&amp;',7,0]])
        page = docs.render(self.page.read_text(), self.data, {}, evidence)
        self.assertIn('검증한 소스와 일치', page)
        self.assertNotIn('</div><script>&amp;', page)
        self.assertEqual(page, docs.render(page, self.data, {}, None))
        self.data['digest'] = 'modified'
        stale = docs.render(page, self.data, {}, None)
        self.assertIn('재검증 필요', stale)
        self.assertIn('통과 7건', stale)

    def test_check_never_writes_and_missing_output_is_rebuilt(self):
        template = self.root / 'scripts/contract-overview.html'
        template.parent.mkdir()
        template.write_text('<p>__OPEN_FLOW__</p>')
        output = self.root / 'out' / docs.PAGE
        with patch.object(docs, 'inventory', return_value=([], [])), \
             patch.object(docs, 'source_hashes', return_value={}), \
             patch.object(docs, 'shared_book', return_value=self.root/'absent'), \
             patch.dict(docs.os.environ, {'RADIUS_SHARED_BOOK': ''}):
            before = self.page.read_bytes()
            self.assertFalse(docs.generate(self.root, check=True))
            self.assertEqual(before, self.page.read_bytes())
            self.assertFalse(output.exists())
            docs.generate(self.root)
            self.assertIn('../../docs/protocol-implementation.ko.html#open-flow', output.read_text())
            self.assertTrue(docs.generate(self.root, check=True))
            output.write_text('local note\n'+output.read_text())
            self.assertTrue(docs.generate(self.root))
            self.assertTrue(output.read_text().startswith('local note'))

    def test_missing_marker_and_inconsistent_totals_fail(self):
        with self.assertRaises(ValueError):
            docs.replace('manual content', 'tests', '0')
        evidence = self.root / docs.EVIDENCE
        evidence.parent.mkdir(parents=True)
        evidence.write_text(json.dumps({'total_passed': 2, 'suites': [{'name':'unit','passed':1,'failed':0}]}))
        with self.assertRaises(ValueError):
            docs.test_summary(self.root)
