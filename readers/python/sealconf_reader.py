# MIT License
#
# Copyright (c) 2026 TheLinuxSeal
#
# Permission is hereby granted, free of charge, to any person obtaining a copy
# of this software and associated documentation files (the "Software"), to deal
# in the Software without restriction, including without limitation the rights
# to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
# copies of the Software, and to permit persons to whom the Software is
# furnished to do so, subject to the following conditions:
#
# The above copyright notice and this permission notice shall be included in all
# copies or substantial portions of the Software.
#
# THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
# IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
# FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
# AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
# LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
# OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
# SOFTWARE.

"""Reads compiled Seal Config files (``.slcfc``).

    config = Config.load("game.slcfc")
    name = config.get_string("profiles.small.name")

    profiles = config.get_object("profiles")
    for key in profiles.keys():
        profile = profiles.get_object(quote_key(key))
        print(key, profile.get_u8("render_distance"))

Paths separate keys with dots. A key that contains a dot or starts with a quote
must be quoted, as in ``profiles."v1.0".name``; ``quote_key`` does this. A number
selects an item of a list, counted from 0, as in ``addresses.0.port``.
"""

from __future__ import annotations

import enum
import os
import re
import struct
from decimal import Decimal
from typing import Any, Callable, Dict, List, Tuple, TypeVar, Union

__all__ = ["FORMAT_VERSION", "Config", "ConfigError", "Kind", "quote_key", "source_hash"]

T = TypeVar("T")

#: The version of the compiled format that this reader understands.
FORMAT_VERSION = 1

# The compiler never nests objects deeper than this.
_MAX_NESTING = 128

_MIN_INT = -(2**63)
_MAX_INT = 2**64 - 1

_HEADER = re.compile(r"//sealconf ([0-9]+) ([^\n]*)\n")
_HASH = re.compile(r"[0-9a-f]{64}")
_INDEX = re.compile(r"0|[1-9][0-9]*")
_IDENT = re.compile(r"[A-Za-z_][A-Za-z0-9_]*")
_NUMBER_CHARS = re.compile(r"[A-Za-z0-9.+-]*")
_NUMBER = re.compile(r"-?(?:0|[1-9][0-9]*)(\.[0-9]+)?(e-?[0-9]+)?")
_PLAIN_TEXT = re.compile(r'[^"\\\n\r\t]*')
_ESCAPES = {'"': '"', "\\": "\\", "n": "\n", "r": "\r", "t": "\t"}


class ConfigError(ValueError):
    """A compiled file is not valid, or a value is missing or does not fit."""


class Kind(enum.Enum):
    """What a value is, as ``Config.kind`` returns it."""

    #: From the i64 minimum to the u64 maximum. It can also be read as a float.
    INT = "int"
    FLOAT = "float"
    BOOL = "bool"
    STRING = "string"
    LIST = "list"
    OBJECT = "object"


class _FloatText(str):
    """The text of a finite float, kept so that reading an f32 rounds only once."""


class Config:
    """A compiled config, or one of the objects inside it.

    Every method that takes a path raises ``ConfigError`` if nothing is there or
    if the value does not fit the type.
    """

    __slots__ = ("_path", "_values")

    def __init__(self) -> None:
        # The path of this object from the root, for error messages. Keys are quoted
        # where they need it.
        self._path: Tuple[str, ...] = ()
        self._values: Dict[str, Any] = {}

    @staticmethod
    def load(file: Union[str, "os.PathLike[str]"]) -> Config:
        """Loads a file. Raises ``OSError`` if it cannot be read."""
        name = os.fspath(file)
        with open(name, "rb") as stream:
            data = stream.read()
        try:
            return Config.parse(data.decode("utf-8"))
        except UnicodeDecodeError:
            raise ConfigError(f"{name}: file is not valid UTF-8") from None
        except ConfigError as error:
            raise ConfigError(f"{name}: {error}") from None

    @staticmethod
    def parse(text: str) -> Config:
        _, start = _parse_header(text)
        return _Parser(text, start).object(())

    # Structure

    def get_object(self, path: str) -> Config:
        """Finds an object inside this one."""
        value, shown = self._find(path)
        return self._as_object(value, shown)

    def get_object_list(self, path: str) -> List[Config]:
        """Finds every object in a list of objects."""
        value, shown = self._find(path)
        if type(value) is not list:
            raise self._error(shown, f"should be a list of objects, but is {_describe(value)}")
        return [self._as_object(item, [*shown, str(i)]) for i, item in enumerate(value)]

    def length(self, path: str) -> int:
        """The number of items in a list of any kind."""
        value, shown = self._find(path)
        if type(value) is not list:
            raise self._error(shown, f"should be a list, but is {_describe(value)}")
        return len(value)

    def kind(self, path: str) -> Kind:
        """What is at a path, for fields whose type the application does not know."""
        return _KINDS[type(self._find(path)[0])]

    def contains(self, path: str) -> bool:
        """Whether there is a value or an object at a path."""
        try:
            self._find(path)
        except ConfigError:
            return False
        return True

    def keys(self) -> List[str]:
        """The names directly inside this object, in the order of the file."""
        return list(self._values)

    # Single values

    def get_u8(self, path: str) -> int:
        return self._get(path, _read_u8)

    def get_u16(self, path: str) -> int:
        return self._get(path, _read_u16)

    def get_u32(self, path: str) -> int:
        return self._get(path, _read_u32)

    def get_u64(self, path: str) -> int:
        return self._get(path, _read_u64)

    def get_i8(self, path: str) -> int:
        return self._get(path, _read_i8)

    def get_i16(self, path: str) -> int:
        return self._get(path, _read_i16)

    def get_i32(self, path: str) -> int:
        return self._get(path, _read_i32)

    def get_i64(self, path: str) -> int:
        return self._get(path, _read_i64)

    def get_f32(self, path: str) -> float:
        """Reads a float rounded to 32 bits, as other languages would see it."""
        return self._get(path, _read_f32)

    def get_f64(self, path: str) -> float:
        return self._get(path, _read_f64)

    def get_bool(self, path: str) -> bool:
        return self._get(path, _read_bool)

    def get_string(self, path: str) -> str:
        return self._get(path, _read_string)

    # Lists

    def get_u8_list(self, path: str) -> List[int]:
        return self._get_list(path, "u8", _read_u8)

    def get_u16_list(self, path: str) -> List[int]:
        return self._get_list(path, "u16", _read_u16)

    def get_u32_list(self, path: str) -> List[int]:
        return self._get_list(path, "u32", _read_u32)

    def get_u64_list(self, path: str) -> List[int]:
        return self._get_list(path, "u64", _read_u64)

    def get_i8_list(self, path: str) -> List[int]:
        return self._get_list(path, "i8", _read_i8)

    def get_i16_list(self, path: str) -> List[int]:
        return self._get_list(path, "i16", _read_i16)

    def get_i32_list(self, path: str) -> List[int]:
        return self._get_list(path, "i32", _read_i32)

    def get_i64_list(self, path: str) -> List[int]:
        return self._get_list(path, "i64", _read_i64)

    def get_f32_list(self, path: str) -> List[float]:
        return self._get_list(path, "f32", _read_f32)

    def get_f64_list(self, path: str) -> List[float]:
        return self._get_list(path, "f64", _read_f64)

    def get_bool_list(self, path: str) -> List[bool]:
        return self._get_list(path, "bool", _read_bool)

    def get_string_list(self, path: str) -> List[str]:
        return self._get_list(path, "string", _read_string)

    # Internals

    def _get(self, path: str, read: Callable[[Any], T]) -> T:
        value, shown = self._find(path)
        try:
            return read(value)
        except _Mismatch as error:
            raise self._error(shown, str(error)) from None

    def _get_list(self, path: str, name: str, read: Callable[[Any], T]) -> List[T]:
        value, shown = self._find(path)
        if type(value) is not list:
            raise self._error(shown, str(_mismatch(value, name + "[]")))
        items: List[T] = []
        for item in value:
            try:
                items.append(read(item))
            except _Mismatch as error:
                raise self._error([*shown, str(len(items))], str(error)) from None
        return items

    def _find(self, path: str) -> Tuple[Any, List[str]]:
        """Finds a value. Also returns its path inside this object, for messages."""
        value: Any = self
        shown: List[str] = []
        for key in _parse_path(path):
            if type(value) is list and _INDEX.fullmatch(key):
                shown.append(key)
                # Python refuses to convert very long integers.
                index = int(key) if len(key) < 20 else len(value)
                if index >= len(value):
                    items = "1 item" if len(value) == 1 else f"{len(value)} items"
                    raise self._error(shown, f"does not exist; the list has {items}")
                value = value[index]
                continue
            values = self._as_object(value, shown)._values
            shown.append(quote_key(key))
            if key not in values:
                raise self._error(shown, "does not exist")
            value = values[key]
        return value, shown

    def _as_object(self, value: Any, shown: List[str]) -> Config:
        if isinstance(value, Config):
            return value
        kind = "a list" if type(value) is list else "a value"
        raise self._error(shown, f"is {kind}, not an object")

    def _error(self, shown: List[str], problem: str) -> ConfigError:
        """Describes a problem at a path inside this object."""
        return ConfigError(f"`{'.'.join((*self._path, *shown))}` {problem}")


def source_hash(text: str) -> str:
    """Returns the source hash in a compiled file's header.

    It is ``SHA-256(SHA-256(template) || SHA-256(config))``, in hexadecimal. The
    rest of the file is not read.
    """
    return _parse_header(text)[0]


def quote_key(key: str) -> str:
    """Writes a key so that it can be used in a path, whatever it contains."""
    return key if _IDENT.fullmatch(key) else _quote(key)


def _quote(text: str) -> str:
    for char, escape in (("\\", "\\\\"), ('"', '\\"'), ("\n", "\\n"), ("\r", "\\r"), ("\t", "\\t")):
        text = text.replace(char, escape)
    return f'"{text}"'


# Conversions. These raise _Mismatch, to which the path is added later.


class _Mismatch(Exception):
    pass


_KINDS = {
    int: Kind.INT,
    _FloatText: Kind.FLOAT,
    bool: Kind.BOOL,
    str: Kind.STRING,
    list: Kind.LIST,
    Config: Kind.OBJECT,
}
_DESCRIPTIONS = {
    Kind.INT: "a number",
    Kind.FLOAT: "a float",
    Kind.BOOL: "a bool",
    Kind.STRING: "a string",
    Kind.LIST: "a list",
    Kind.OBJECT: "an object",
}


def _describe(value: Any) -> str:
    return _DESCRIPTIONS[_KINDS[type(value)]]


def _mismatch(value: Any, expected: str) -> _Mismatch:
    if isinstance(value, Config):
        return _Mismatch("is an object, not a value")
    return _Mismatch(f"should be {expected}, but is {_describe(value)}")


def _int_reader(name: str, low: int, high: int) -> Callable[[Any], int]:
    def read(value: Any) -> int:
        # Not isinstance, since a bool is also an int in Python.
        if type(value) is not int:
            raise _mismatch(value, name)
        if not low <= value <= high:
            raise _Mismatch(f"is {value}, which does not fit in {name}")
        return value

    return read


_read_u8 = _int_reader("u8", 0, 2**8 - 1)
_read_u16 = _int_reader("u16", 0, 2**16 - 1)
_read_u32 = _int_reader("u32", 0, 2**32 - 1)
_read_u64 = _int_reader("u64", 0, 2**64 - 1)
_read_i8 = _int_reader("i8", -(2**7), 2**7 - 1)
_read_i16 = _int_reader("i16", -(2**15), 2**15 - 1)
_read_i32 = _int_reader("i32", -(2**31), 2**31 - 1)
_read_i64 = _int_reader("i64", -(2**63), 2**63 - 1)


def _float_text(value: Any, name: str) -> str:
    if type(value) is int or type(value) is _FloatText:
        return str(value)
    raise _mismatch(value, name)


def _read_f64(value: Any) -> float:
    # The parser has already checked that it fits.
    return float(_float_text(value, "f64"))


def _read_f32(value: Any) -> float:
    text = _float_text(value, "f32")
    single = _round_to_f32(text)
    if single is None:
        raise _Mismatch(f"is {text}, which does not fit in f32")
    return single


def _f32_from_bits(bits: int) -> float:
    result: float = struct.unpack("<f", struct.pack("<I", bits))[0]
    return result


# Halfway between the largest f32 and the next power of two. Numbers from here on
# round to infinity.
_F32_LIMIT = (2 - 2**-24) * 2.0**127
_F32_MAX_BITS = 0x7F7FFFFF


def _round_to_f32(text: str) -> Union[float, None]:
    """Rounds a number to the nearest f32, or returns ``None`` if it is too large.

    Python can only round text to an f64, and rounding that again to an f32 goes
    wrong if the f64 lands exactly halfway between two of them. In that case the
    text itself decides which side it was on.
    """
    double = float(text)
    size = abs(double)
    if size > _F32_LIMIT:
        return None
    if size == _F32_LIMIT:
        bits = _F32_MAX_BITS
    else:
        bits = struct.unpack("<I", struct.pack("<f", size))[0]
        if _f32_from_bits(bits) > size:
            bits -= 1
    # `size` is now at or above this f32, and below the next one.
    low = _f32_from_bits(bits)
    high = _f32_from_bits(bits + 1) if bits < _F32_MAX_BITS else 2.0**128
    middle = (low + high) / 2
    if size == middle:
        exact = Decimal(text).copy_abs()
        above = exact > Decimal(size)
        exactly = exact == Decimal(size)
        # An exact tie goes to the f32 whose last bit is zero.
        up = above or (exactly and bits % 2 == 1)
    else:
        up = size > middle
    if up and bits == _F32_MAX_BITS:
        return None
    result = high if up else low
    return -result if text.startswith("-") else result


def _read_bool(value: Any) -> bool:
    if type(value) is not bool:
        raise _mismatch(value, "bool")
    return value


def _read_string(value: Any) -> str:
    if type(value) is not str:
        raise _mismatch(value, "string")
    return value


# Parsing


def _parse_header(text: str) -> Tuple[str, int]:
    """Checks the header. Returns the source hash and where the body starts."""
    invalid = ConfigError("1:1: not a compiled Seal Config file")
    match = _HEADER.match(text)
    if not match:
        raise invalid
    version, source = match.groups()
    if version != str(FORMAT_VERSION):
        raise ConfigError(f"1:1: unsupported format version {version}")
    if not _HASH.fullmatch(source):
        raise invalid
    return source, match.end()


def _parse_path(path: str) -> List[str]:
    """Splits a path given by the application into keys."""
    invalid = ConfigError(f"invalid path {_quote(path)}")
    parser = _Parser(path, 0)
    keys = []
    while True:
        if parser.peek() == '"':
            try:
                key = parser.string()
            except ConfigError:
                raise invalid from None
        else:
            end = path.find(".", parser.index)
            end = len(path) if end < 0 else end
            key = path[parser.index : end]
            parser.index = end
        if not key:
            raise invalid
        keys.append(key)
        if not parser.peek():
            return keys
        if not parser.eat("."):
            raise invalid


class _Parser:
    def __init__(self, text: str, start: int) -> None:
        self.text = text
        self.start = start
        self.index = start

    def peek(self) -> str:
        """The next character, or an empty string at the end."""
        return self.text[self.index : self.index + 1]

    def eat(self, char: str) -> bool:
        found = self.peek() == char
        if found:
            self.index += 1
        return found

    def error(self, index: int, message: str) -> ConfigError:
        # Line breaks are never allowed, so the body is always line 2.
        return ConfigError(f"2:{index - self.start + 1}: {message}")

    def unexpected(self, expected: str) -> ConfigError:
        found = f"`{self.peek()}`" if self.peek() else "end of file"
        return self.error(self.index, f"expected {expected}, found {found}")

    def object(self, path: Tuple[str, ...]) -> Config:
        """Parses up to the end of the object, or of the file for the root."""
        end = "}" if path else ""
        result = Config()
        result._path = path
        need_key = False
        while True:
            if self.peek() == end and not need_key:
                self.index += len(end)
                return result

            start = self.index
            key = self.key(need_key or not path)
            key_path = self.enter(path, quote_key(key), start)
            if key in result._values:
                raise self.error(start, f"`{'.'.join(key_path)}` appears twice")
            value: Any
            if self.eat("{"):
                need_key = False
                value = self.object(key_path)
            elif self.eat("="):
                value = self.value(key_path)
                need_key = self.eat(";")
                if not need_key and self.peek() != end:
                    raise self.unexpected("`;` or `}`" if path else "`;`")
            else:
                raise self.unexpected("`=` or `{`")
            result._values[key] = value

    def enter(self, path: Tuple[str, ...], shown: str, start: int) -> Tuple[str, ...]:
        """Extends a path with a part that starts at ``start``."""
        if len(path) == _MAX_NESTING:
            raise self.error(start, f"nested more than {_MAX_NESTING} levels deep")
        return (*path, shown)

    def key(self, only_key: bool) -> str:
        start = self.index
        if self.peek() == '"':
            key = self.string()
            if not key:
                raise self.error(start, "keys cannot be empty")
            return key
        match = _IDENT.match(self.text, start)
        if not match:
            raise self.unexpected("a key" if only_key else "a key or `}`")
        self.index = match.end()
        return match.group()

    def value(self, path: Tuple[str, ...]) -> Any:
        if not self.eat("["):
            return self.single_value()
        items: List[Any] = []
        if self.eat("]"):
            return items
        # A list holds either objects or plain values.
        objects = self.peek() == "{"
        while True:
            if objects:
                start = self.index
                if not self.eat("{"):
                    raise self.unexpected("`{`")
                items.append(self.object(self.enter(path, str(len(items)), start)))
            elif self.peek() == "[":
                raise self.error(self.index, "lists cannot be nested")
            else:
                items.append(self.single_value())
            if self.eat("]"):
                return items
            if not self.eat(","):
                raise self.unexpected("`,` or `]`")

    def single_value(self) -> Any:
        char = self.peek()
        if char == '"':
            return self.string()
        if char and char in "-0123456789":
            return self.number()
        for word, value in (("true", True), ("false", False)):
            if self.text.startswith(word, self.index):
                self.index += len(word)
                return value
        raise self.unexpected("a value")

    def number(self) -> Union[int, _FloatText]:
        start = self.index
        match = _NUMBER_CHARS.match(self.text, start)
        text = match.group() if match else ""
        self.index += len(text)
        number = _NUMBER.fullmatch(text)
        if not number:
            raise self.error(start, "invalid number")
        if number.group(1) or number.group(2):
            if abs(float(text)) != float("inf"):
                return _FloatText(text)
        # Python refuses to convert very long integers, so check the length first.
        elif len(text) <= 21 and _MIN_INT <= int(text) <= _MAX_INT:
            return int(text)
        raise self.error(start, "number is out of range")

    def string(self) -> str:
        """Parses a string whose opening quote is the next character."""
        start = self.index
        self.index += 1
        parts = []
        while True:
            match = _PLAIN_TEXT.match(self.text, self.index)
            if match:
                parts.append(match.group())
                self.index = match.end()
            index = self.index
            char = self.peek()
            self.index += 1
            if not char:
                raise self.error(start, 'string is missing its closing `"`')
            if char == '"':
                return "".join(parts)
            if char != "\\":
                raise self.error(index, "line breaks and tabs must be escaped")
            escape = _ESCAPES.get(self.peek())
            if escape is None:
                raise self.error(index, "unknown escape")
            parts.append(escape)
            self.index += 1
