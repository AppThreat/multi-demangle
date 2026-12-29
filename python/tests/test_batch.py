"""Batch forms of the structured and classification calls."""

import ast
import threading
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

import multi_demangle
import pytest

SYMBOLS = [
    "_ZN3foo3barEv",
    "libc.so.6",
    "_Z1hic",
    "_ZN3foo3barEv",  # duplicate, interleaved
    "$s4main3fooyyF",
    "libc.so.6",
    "__imp_?h@@YAXH@Z",
    "_Z1hic@GLIBC_2.2.5",
    "_ZN3std2io4Read11read_to_end17hb85a0f6802e14499E",
    "-[Foo bar:]",
]


def as_dicts(infos):
    return [None if info is None else info.to_dict() for info in infos]


def single_structured(symbols, **kwargs):
    return as_dicts(
        multi_demangle.demangle_symbol_structured(s, **kwargs) for s in symbols
    )


@pytest.mark.parametrize("unique", [True, False])
def test_structured_batch_matches_single_calls_in_order(unique):
    result = multi_demangle.demangle_symbols_structured(SYMBOLS, unique=unique)
    assert type(result) is list
    assert as_dicts(result) == single_structured(SYMBOLS)
    assert result[1] is None


@pytest.mark.parametrize("unique", [True, False])
def test_classify_batch_matches_single_calls_in_order(unique):
    result = multi_demangle.classify_symbols(SYMBOLS, unique=unique)
    assert result == [multi_demangle.classify_symbol(s) for s in SYMBOLS]


def test_structured_batch_honors_options():
    options = multi_demangle.DemangleOptions.name_only()
    result = multi_demangle.demangle_symbols_structured(SYMBOLS, options)
    assert as_dicts(result) == single_structured(SYMBOLS, options=options)


def test_structured_duplicates_share_one_object():
    symbols = ["_Z1hic", "_ZN3foo3barEv", "_Z1hic"]
    result = multi_demangle.demangle_symbols_structured(symbols)
    assert result[0] is result[2]
    assert result[0] is not result[1]
    independent = multi_demangle.demangle_symbols_structured(symbols, unique=False)
    assert independent[0] is not independent[2]


def test_structured_result_is_read_only():
    (info,) = multi_demangle.demangle_symbols_structured(["_Z1hic"])
    with pytest.raises(AttributeError):
        info.name = "other"
    info.namespace.append("changed")
    assert info.namespace == []


@pytest.mark.parametrize("unique", [True, False])
def test_classify_duplicates_get_their_own_dicts(unique):
    symbols = ["_Z1hic@GLIBC_2.2.5", "_Z1hic@GLIBC_2.2.5"]
    first, second = multi_demangle.classify_symbols(symbols, unique=unique)
    assert first == second
    assert first is not second
    assert first["decorations"] is not second["decorations"]
    assert first["decorations"][0] is not second["decorations"][0]
    first["status"] = "changed"
    first["decorations"][0]["value"] = "changed"
    assert second == multi_demangle.classify_symbol(symbols[0])


BATCH_FUNCTIONS = [
    multi_demangle.demangle_symbols_structured,
    multi_demangle.classify_symbols,
]


@pytest.mark.parametrize("batch", BATCH_FUNCTIONS)
def test_batch_accepts_any_iterable(batch):
    def comparable(result):
        return [r.to_dict() if hasattr(r, "to_dict") else r for r in result]

    expected = comparable(batch(SYMBOLS))
    for symbols in (tuple(SYMBOLS), (s for s in SYMBOLS), map(str, SYMBOLS)):
        assert comparable(batch(symbols)) == expected
    assert batch([]) == []


@pytest.mark.parametrize("batch", BATCH_FUNCTIONS)
def test_batch_rejects_bare_strings_and_non_strings(batch):
    with pytest.raises(TypeError, match="not a single string"):
        batch("_Z1hic")
    with pytest.raises(TypeError):
        batch([1, 2, 3])
    with pytest.raises(TypeError):
        batch(1)


def test_structured_batch_rejects_normalize():
    options = multi_demangle.DemangleOptions(normalize=True)
    with pytest.raises(ValueError, match="normalize is not supported"):
        multi_demangle.demangle_symbols_structured(["_Z1hic"], options=options)
    with pytest.raises(ValueError, match="normalize is not supported"):
        multi_demangle.demangle_symbols_structured([], options)


def test_concurrent_batches_match_serial_results():
    # On free-threaded builds these calls really overlap, including inside the
    # vendored C++ Swift demangler.
    symbols = SYMBOLS * 50
    structured = single_structured(symbols)
    classified = [multi_demangle.classify_symbol(s) for s in symbols]
    shared = multi_demangle.demangle_symbols_structured(symbols)
    workers = 8
    barrier = threading.Barrier(workers)

    def run(_):
        barrier.wait()
        return (
            as_dicts(shared),
            as_dicts(multi_demangle.demangle_symbols_structured(symbols, unique=False)),
            as_dicts(multi_demangle.demangle_symbols_structured(symbols)),
            multi_demangle.classify_symbols(symbols, unique=False),
            multi_demangle.classify_symbols(symbols),
        )

    with ThreadPoolExecutor(workers) as pool:
        for held, independent, deduped, each, once in pool.map(run, range(workers)):
            assert held == independent == deduped == structured
            assert each == once == classified


def test_every_public_name_is_listed_in_the_package_stub():
    stub = Path(multi_demangle.__file__).with_name("__init__.pyi")
    tree = ast.parse(stub.read_text(encoding="utf-8"))
    imported = {
        alias.name
        for node in tree.body
        if isinstance(node, ast.ImportFrom)
        for alias in node.names
    }
    (listed,) = [
        ast.literal_eval(node.value)
        for node in tree.body
        if isinstance(node, ast.Assign) and node.targets[0].id == "__all__"
    ]
    public = {
        name
        for name in dir(multi_demangle.multi_demangle)
        if not name.startswith("_")
    }
    assert public - imported == set()
    assert public - set(listed) == set()
    assert set(multi_demangle.__all__) == set(listed)
