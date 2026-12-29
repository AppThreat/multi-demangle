# -*- coding: utf-8 -*-
"""Canonical names used to match source call graphs against binaries."""

import pytest

import multi_demangle


@pytest.mark.parametrize(
    "symbol, expected",
    [
        (
            "_ZN3std2io4Read11read_to_end17hb85a0f6802e14499E",
            "std::io::Read::read_to_end",
        ),
        ("<a::Sub<T> as core::fmt::Debug>::fmt", "a::Sub::fmt"),
        ("<impl a::Tr for &mut b::Ty>::m", "b::Ty::m"),
        ("a::f::<u32>::{closure#0}", "a::f::{{closure}}"),
        ("a::f::{{closure}}", "a::f::{{closure}}"),
        ("_Z1hic@GLIBC_2.2.5", "h"),
        ("std::operator<< <char>(std::ostream&, char)", "std::operator<<"),
        ("A<B>::operator->() const", "A::operator->"),
        ("-[Foo bar:blub:]", "-[Foo bar:blub:]"),
        ("memcpy@plt", "memcpy"),
    ],
)
def test_canonical_name(symbol, expected):
    assert multi_demangle.canonical_name(symbol) == expected


@pytest.mark.parametrize("symbol", ["", "   ", "::", "_ZTVN3foo3BarE"])
def test_nothing_usable(symbol):
    assert multi_demangle.canonical_name(symbol) is None


def test_hostile_input_does_not_raise():
    for piece in ["<", "(", "::", "é", "'", '"', "operator", " const", "a<"]:
        multi_demangle.canonical_name(piece * 10_000)
