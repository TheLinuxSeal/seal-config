/*
 * MIT License
 *
 * Copyright (c) 2026 TheLinuxSeal
 *
 * Permission is hereby granted, free of charge, to any person obtaining a copy
 * of this software and associated documentation files (the "Software"), to deal
 * in the Software without restriction, including without limitation the rights
 * to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
 * copies of the Software, and to permit persons to whom the Software is
 * furnished to do so, subject to the following conditions:
 *
 * The above copyright notice and this permission notice shall be included in all
 * copies or substantial portions of the Software.
 *
 * THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
 * IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
 * FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
 * AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
 * LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
 * OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
 * SOFTWARE.
 */
package sealconf;

import java.io.IOException;
import java.math.BigInteger;
import java.nio.charset.CharacterCodingException;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.Collections;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.Set;
import java.util.function.Function;

/**
 * A compiled Seal Config file ({@code .slcfc}), or one of the objects inside it.
 *
 * <pre>{@code
 * Config config = Config.load(Path.of("game.slcfc"));
 * String name = config.getString("profiles.small.name");
 *
 * Config profiles = config.getObject("profiles");
 * for (String key : profiles.keys()) {
 *     Config profile = profiles.getObject(Config.quoteKey(key));
 *     int distance = profile.getU8("render_distance");
 * }
 * }</pre>
 *
 * <p>Paths separate keys with dots. A key that contains a dot or starts with a quote must be
 * quoted, as in {@code profiles."v1.0".name}; {@link #quoteKey} does this. A number selects an
 * item of a list, counted from 0, as in {@code addresses.0.port}.
 *
 * <p>Every method that takes a path throws {@link ConfigException} if nothing is there or if the
 * value does not fit the type. Java has no unsigned types, so those values are returned in the
 * next larger type. Objects of this class never change, so threads can share them.
 */
public final class Config {
    /** The version of the compiled format that this reader understands. */
    public static final int FORMAT_VERSION = 1;

    /** What a value is, as {@link #kind} returns it. */
    public enum Kind {
        /** From the i64 minimum to the u64 maximum. It can also be read as a float. */
        INT,
        FLOAT,
        BOOL,
        STRING,
        LIST,
        OBJECT
    }

    /** The path of this object from the root, for error messages. Keys are already quoted. */
    private final List<String> path;

    /**
     * Values are BigInteger, FloatText, Boolean, String, List or Config. Filled in by the parser
     * and never changed afterwards.
     */
    final Map<String, Object> values = new LinkedHashMap<>();

    Config(List<String> path) {
        this.path = path;
    }

    /** The text of a finite float. Kept as text so that reading an f32 never rounds twice. */
    static final class FloatText {
        final String text;

        FloatText(String text) {
            this.text = text;
        }
    }

    public static Config load(Path file) throws IOException {
        String text;
        try {
            text = Files.readString(file);
        } catch (CharacterCodingException e) {
            throw new ConfigException(file + ": file is not valid UTF-8");
        }
        try {
            return parse(text);
        } catch (ConfigException e) {
            throw new ConfigException(file + ": " + e.getMessage());
        }
    }

    public static Config parse(String text) {
        return new Parser(text).parse();
    }

    /**
     * Returns the source hash in a compiled file's header without reading the rest:
     * {@code SHA-256(SHA-256(template) || SHA-256(config))}, in hexadecimal.
     */
    public static String sourceHash(String text) {
        return Parser.parseHeader(text);
    }

    /** Writes a key so that it can be used in a path, whatever it contains. */
    public static String quoteKey(String key) {
        return Parser.isIdent(key) ? key : Parser.quote(key);
    }

    // Structure

    /** Finds an object inside this one. */
    public Config getObject(String path) {
        return find(path).object();
    }

    /** Finds every object in a list of objects. */
    public List<Config> getObjectList(String path) {
        Found found = find(path);
        if (!(found.value instanceof List)) {
            throw found.error("should be a list of objects, but is " + describe(found.value));
        }
        List<Config> objects = new ArrayList<>();
        for (Object item : (List<?>) found.value) {
            objects.add(found.item(objects.size(), item).object());
        }
        return Collections.unmodifiableList(objects);
    }

    /** The number of items in a list of any kind. */
    public int length(String path) {
        Found found = find(path);
        if (!(found.value instanceof List)) {
            throw found.error("should be a list, but is " + describe(found.value));
        }
        return ((List<?>) found.value).size();
    }

    /** What is at a path, for fields whose type the application does not know. */
    public Kind kind(String path) {
        return kindOf(find(path).value);
    }

    /** Whether there is a value or an object at a path. */
    public boolean contains(String path) {
        try {
            find(path);
            return true;
        } catch (ConfigException e) {
            return false;
        }
    }

    /** The names of the values and objects directly inside this object, in the file's order. */
    public Set<String> keys() {
        return Collections.unmodifiableSet(values.keySet());
    }

    // Single values

    public int getU8(String path) {
        return get(path, Config::readU8);
    }

    public int getU16(String path) {
        return get(path, Config::readU16);
    }

    public long getU32(String path) {
        return get(path, Config::readU32);
    }

    public BigInteger getU64(String path) {
        return get(path, Config::readU64);
    }

    public byte getI8(String path) {
        return get(path, Config::readI8);
    }

    public short getI16(String path) {
        return get(path, Config::readI16);
    }

    public int getI32(String path) {
        return get(path, Config::readI32);
    }

    public long getI64(String path) {
        return get(path, Config::readI64);
    }

    public float getF32(String path) {
        return get(path, Config::readF32);
    }

    public double getF64(String path) {
        return get(path, Config::readF64);
    }

    public boolean getBool(String path) {
        return get(path, Config::readBool);
    }

    public String getString(String path) {
        return get(path, Config::readString);
    }

    // Lists

    public List<Integer> getU8List(String path) {
        return getList(path, "u8", Config::readU8);
    }

    public List<Integer> getU16List(String path) {
        return getList(path, "u16", Config::readU16);
    }

    public List<Long> getU32List(String path) {
        return getList(path, "u32", Config::readU32);
    }

    public List<BigInteger> getU64List(String path) {
        return getList(path, "u64", Config::readU64);
    }

    public List<Byte> getI8List(String path) {
        return getList(path, "i8", Config::readI8);
    }

    public List<Short> getI16List(String path) {
        return getList(path, "i16", Config::readI16);
    }

    public List<Integer> getI32List(String path) {
        return getList(path, "i32", Config::readI32);
    }

    public List<Long> getI64List(String path) {
        return getList(path, "i64", Config::readI64);
    }

    public List<Float> getF32List(String path) {
        return getList(path, "f32", Config::readF32);
    }

    public List<Double> getF64List(String path) {
        return getList(path, "f64", Config::readF64);
    }

    public List<Boolean> getBoolList(String path) {
        return getList(path, "bool", Config::readBool);
    }

    public List<String> getStringList(String path) {
        return getList(path, "string", Config::readString);
    }

    // Conversions. These throw Mismatch, to which the path is added later.

    private static final class Mismatch extends RuntimeException {
        private static final long serialVersionUID = 1L;

        Mismatch(String message) {
            super(message, null, false, false);
        }
    }

    private static int readU8(Object value) {
        return readInt(value, "u8", 8, false).intValue();
    }

    private static int readU16(Object value) {
        return readInt(value, "u16", 16, false).intValue();
    }

    private static long readU32(Object value) {
        return readInt(value, "u32", 32, false).longValue();
    }

    private static BigInteger readU64(Object value) {
        return readInt(value, "u64", 64, false);
    }

    private static byte readI8(Object value) {
        return readInt(value, "i8", 8, true).byteValue();
    }

    private static short readI16(Object value) {
        return readInt(value, "i16", 16, true).shortValue();
    }

    private static int readI32(Object value) {
        return readInt(value, "i32", 32, true).intValue();
    }

    private static long readI64(Object value) {
        return readInt(value, "i64", 64, true).longValue();
    }

    private static BigInteger readInt(Object value, String type, int bits, boolean signed) {
        if (!(value instanceof BigInteger)) {
            throw mismatch(value, type);
        }
        BigInteger number = (BigInteger) value;
        // bitLength leaves out the sign, which needs one of a signed type's bits.
        boolean fits =
                signed
                        ? number.bitLength() < bits
                        : number.signum() >= 0 && number.bitLength() <= bits;
        if (!fits) {
            throw new Mismatch("is " + number + ", which does not fit in " + type);
        }
        return number;
    }

    private static float readF32(Object value) {
        String text = floatText(value, "f32");
        float number = Float.parseFloat(text);
        if (Float.isInfinite(number)) {
            throw new Mismatch("is " + text + ", which does not fit in f32");
        }
        return number;
    }

    private static double readF64(Object value) {
        // The parser has already checked that it fits.
        return Double.parseDouble(floatText(value, "f64"));
    }

    private static String floatText(Object value, String type) {
        if (value instanceof BigInteger) {
            return value.toString();
        }
        if (value instanceof FloatText) {
            return ((FloatText) value).text;
        }
        throw mismatch(value, type);
    }

    private static boolean readBool(Object value) {
        if (value instanceof Boolean) {
            return (Boolean) value;
        }
        throw mismatch(value, "bool");
    }

    private static String readString(Object value) {
        if (value instanceof String) {
            return (String) value;
        }
        throw mismatch(value, "string");
    }

    private static Mismatch mismatch(Object value, String expected) {
        if (value instanceof Config) {
            return new Mismatch("is an object, not a value");
        }
        return new Mismatch("should be " + expected + ", but is " + describe(value));
    }

    private static String describe(Object value) {
        switch (kindOf(value)) {
            case INT:
                return "a number";
            case FLOAT:
                return "a float";
            case BOOL:
                return "a bool";
            case STRING:
                return "a string";
            case LIST:
                return "a list";
            default:
                return "an object";
        }
    }

    private static Kind kindOf(Object value) {
        if (value instanceof BigInteger) {
            return Kind.INT;
        } else if (value instanceof FloatText) {
            return Kind.FLOAT;
        } else if (value instanceof Boolean) {
            return Kind.BOOL;
        } else if (value instanceof String) {
            return Kind.STRING;
        } else if (value instanceof List) {
            return Kind.LIST;
        }
        return Kind.OBJECT;
    }

    private <T> T get(String path, Function<Object, T> read) {
        return find(path).read(read);
    }

    private <T> List<T> getList(String path, String type, Function<Object, T> read) {
        Found found = find(path);
        if (!(found.value instanceof List)) {
            throw found.error(mismatch(found.value, type + "[]").getMessage());
        }
        List<T> items = new ArrayList<>();
        for (Object item : (List<?>) found.value) {
            items.add(found.item(items.size(), item).read(read));
        }
        return Collections.unmodifiableList(items);
    }

    // Finding

    /** A value with its path from the root, for error messages. */
    private static final class Found {
        final Object value;
        private final Found parent;
        private final String shown;

        Found(Object value, Found parent, String shown) {
            this.value = value;
            this.parent = parent;
            this.shown = shown;
        }

        Found item(int index, Object item) {
            return new Found(item, this, String.valueOf(index));
        }

        Config object() {
            if (value instanceof Config) {
                return (Config) value;
            }
            throw error("is " + (value instanceof List ? "a list" : "a value") + ", not an object");
        }

        <T> T read(Function<Object, T> read) {
            try {
                return read.apply(value);
            } catch (Mismatch e) {
                throw error(e.getMessage());
            }
        }

        ConfigException error(String problem) {
            List<String> path = new ArrayList<>();
            Found found = this;
            for (; found.parent != null; found = found.parent) {
                path.add(found.shown);
            }
            Collections.reverse(path);
            // The first is the object that the search started from.
            path.addAll(0, ((Config) found.value).path);
            return new ConfigException("`" + String.join(".", path) + "` " + problem);
        }
    }

    private Found find(String path) {
        Found found = new Found(this, null, null);
        for (String key : Parser.parsePath(path)) {
            if (found.value instanceof List && Parser.isIndex(key)) {
                List<?> items = (List<?>) found.value;
                // A list never has an index of ten digits or more.
                int index = key.length() < 10 ? Integer.parseInt(key) : items.size();
                if (index >= items.size()) {
                    String count = items.size() + (items.size() == 1 ? " item" : " items");
                    throw new Found(null, found, key)
                            .error("does not exist; the list has " + count);
                }
                found = found.item(index, items.get(index));
                continue;
            }
            Object value = found.object().values.get(key);
            found = new Found(value, found, quoteKey(key));
            if (value == null) {
                throw found.error("does not exist");
            }
        }
        return found;
    }
}
