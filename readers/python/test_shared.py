"""Runs the cases that all readers share. See readers/tests/README.md.

Arguments are other compiled files that must also load.
"""

import random
import struct
import sys
import tempfile
from fractions import Fraction
from pathlib import Path

import sealconf_reader
from sealconf_reader import Config, ConfigError, quote_key, source_hash

SHARED = Path(__file__).resolve().parent.parent / "tests"

checks = 0
failures = 0


def check(name, actual, expected):
    global checks, failures
    checks += 1
    if actual != expected:
        failures += 1
        print(f"FAILED {name}\n  expected: {expected}\n  actual:   {actual}")


def read_text(file):
    return file.read_bytes().decode("utf-8")


def files(directory):
    found = sorted((SHARED / directory).glob("*.slcfc"))
    assert found, f"no cases in {directory}"
    return found


def quote(text):
    # A key that is not an identifier is always quoted.
    return '"' + quote_key(" " + text)[2:]


def show(type_name, value):
    if type_name == "f32":
        return struct.pack(">f", value).hex()
    if type_name == "f64":
        return struct.pack(">d", value).hex()
    if type_name == "bool":
        assert type(value) is bool
        return str(value).lower()
    if type_name == "string":
        assert type(value) is str
        return quote(value)
    assert type(value) is int
    return str(value)


def show_keys(config):
    return "[" + ",".join(map(quote, config.keys())) + "]"


def run(config, type_name, path):
    if type_name == "contains":
        return str(config.contains(path)).lower()
    if type_name == "kind":
        return config.kind(path).value
    if type_name == "length":
        return str(config.length(path))
    if type_name == "object":
        return show_keys(config.get_object(path))
    if type_name == "object[]":
        return "[" + ",".join(map(show_keys, config.get_object_list(path))) + "]"
    if type_name.endswith("[]"):
        item = type_name[:-2]
        values = getattr(config, f"get_{item}_list")(path)
        return "[" + ",".join(show(item, value) for value in values) + "]"
    return show(type_name, getattr(config, f"get_{type_name}")(path))


def error_of(action):
    try:
        action()
    except ConfigError as error:
        return str(error)
    return "no error"


def shared_cases():
    for file in files("invalid"):
        text = read_text(file)
        expected = read_text(file.with_suffix(".expected"))[:-1]
        check(file, error_of(lambda: Config.parse(text)), expected)
    for file in files("valid"):
        config = Config.load(file)
        for line in read_text(file.with_suffix(".get")).split("\n")[:-1]:
            type_name, path, expected = line.split("\t")
            try:
                actual = run(config, type_name, path)
            except ConfigError as error:
                actual = f"error: {error}"
            check(f"{file}: {type_name} {path}", actual, expected)


def other_cases():
    config = Config.parse(f"//sealconf 1 {'0' * 64}\na{{b{{c=1}}}}")
    b = config.get_object("a").get_object("b")
    message = "`a.b.c` should be bool, but is a number"
    check("nested path", error_of(lambda: b.get_bool("c")), message)
    with tempfile.TemporaryDirectory() as directory:
        file = Path(directory) / "bad.slcfc"
        file.write_bytes(b"a\xff")
        message = f"{file}: file is not valid UTF-8"
        check("invalid UTF-8", error_of(lambda: Config.load(file)), message)


def f32_rounding():
    """Compares rounding with exact arithmetic, mostly around halfway points."""
    source = random.Random(1)
    limit = Fraction(2**128)

    def exact(bits):
        if bits > 0x7F7FFFFF:
            return limit
        return Fraction(struct.unpack("<f", struct.pack("<I", bits))[0])

    for i in range(3000):
        bits = source.choice([0, 1, 0x7FFFFF, 0x7F7FFFFF, source.randrange(0x7F800000)])
        low, high = exact(bits), exact(bits + 1)
        middle = (low + high) / 2
        # Every such fraction has a power of two below, so it ends in decimal.
        scale = middle.denominator.bit_length() - 1
        digits = str(middle.numerator * 5**scale)
        offset = i % 3
        if offset == 0:
            up = bits % 2 == 1
        elif offset == 1:
            digits, scale, up = digits + "1", scale + 1, True
        else:
            digits, scale, up = str(int(digits) * 10 - 1), scale + 1, False
        text = f"{digits}e-{scale}"
        expected = None if up and bits == 0x7F7FFFFF else float(high if up else low)
        for sign in ("", "-"):
            actual = sealconf_reader._round_to_f32(sign + text)
            wanted = -expected if sign and expected is not None else expected
            check(f"f32 {sign}{text}", repr(actual), repr(wanted))


def main():
    shared_cases()
    other_cases()
    f32_rounding()
    for name in sys.argv[1:]:
        text = read_text(Path(name))
        Config.parse(text)
        check(name, source_hash(text), text.split("\n")[0][-64:])
    print(f"{checks} checks, {failures} failures")
    return 1 if failures else 0


if __name__ == "__main__":
    sys.exit(main())
