// Copyright (c) 2026 TheLinuxSeal
// SPDX-License-Identifier: MIT (the full text is in Config.java)

package sealconf;

import java.math.BigInteger;
import java.util.ArrayList;
import java.util.List;
import java.util.regex.Pattern;

/** Parses compiled files and paths. */
final class Parser {
    /** The compiler never nests objects deeper than this. */
    private static final int MAX_NESTING = 128;

    private static final Pattern HASH = Pattern.compile("[0-9a-f]{64}");
    private static final BigInteger MIN_INT = BigInteger.valueOf(Long.MIN_VALUE);
    private static final BigInteger MAX_INT = BigInteger.ONE.shiftLeft(64).subtract(BigInteger.ONE);

    /** What peek returns at the end of the text. */
    private static final int END = -1;

    private final String text;
    private int index = 0;
    private int line = 1;
    private int column = 1;
    /** The path to the current place, for messages. */
    private final List<String> path = new ArrayList<>();

    Parser(String text) {
        this.text = text;
    }

    Config parse() {
        parseHeader(text);
        index = text.indexOf('\n') + 1;
        line = 2;
        return object();
    }

    /** Checks the header and returns the source hash. */
    static String parseHeader(String text) {
        ConfigException invalid = new ConfigException("1:1: not a compiled Seal Config file");
        String prefix = "//sealconf ";
        int end = text.indexOf('\n');
        if (end < 0 || !text.startsWith(prefix)) {
            throw invalid;
        }
        String header = text.substring(prefix.length(), end);
        int space = header.indexOf(' ');
        if (space < 0) {
            throw invalid;
        }
        String version = header.substring(0, space);
        String hash = header.substring(space + 1);
        if (!isDigits(version)) {
            throw invalid;
        }
        if (!version.equals(String.valueOf(Config.FORMAT_VERSION))) {
            throw new ConfigException("1:1: unsupported format version " + version);
        }
        if (!HASH.matcher(hash).matches()) {
            throw invalid;
        }
        return hash;
    }

    /** Splits a path given by the application into keys. */
    static List<String> parsePath(String path) {
        ConfigException invalid = new ConfigException("invalid path " + quote(path));
        Parser parser = new Parser(path);
        List<String> keys = new ArrayList<>();
        while (true) {
            String key;
            if (parser.peek() == '"') {
                try {
                    key = parser.string();
                } catch (ConfigException e) {
                    throw invalid;
                }
            } else {
                int start = parser.index;
                while (parser.peek() != END && parser.peek() != '.') {
                    parser.bump();
                }
                key = path.substring(start, parser.index);
            }
            if (key.isEmpty()) {
                throw invalid;
            }
            keys.add(key);
            int next = parser.bump();
            if (next == END) {
                return keys;
            }
            if (next != '.') {
                throw invalid;
            }
        }
    }

    // Text helpers

    static boolean isIdent(String text) {
        if (text.isEmpty() || !isIdentStart(text.charAt(0))) {
            return false;
        }
        return text.chars().allMatch(Parser::isIdentPart);
    }

    private static boolean isIdentStart(int c) {
        return (c >= 'a' && c <= 'z') || (c >= 'A' && c <= 'Z') || c == '_';
    }

    private static boolean isIdentPart(int c) {
        return isIdentStart(c) || isDigit(c);
    }

    private static boolean isDigit(int c) {
        return c >= '0' && c <= '9';
    }

    private static boolean isDigits(String text) {
        return !text.isEmpty() && text.chars().allMatch(Parser::isDigit);
    }

    static String quote(String text) {
        StringBuilder out = new StringBuilder("\"");
        for (int i = 0; i < text.length(); i++) {
            char c = text.charAt(i);
            switch (c) {
                case '"':
                    out.append("\\\"");
                    break;
                case '\\':
                    out.append("\\\\");
                    break;
                case '\n':
                    out.append("\\n");
                    break;
                case '\r':
                    out.append("\\r");
                    break;
                case '\t':
                    out.append("\\t");
                    break;
                default:
                    out.append(c);
            }
        }
        return out.append('"').toString();
    }

    /** Whether part of a path can select an item of a list. */
    static boolean isIndex(String text) {
        return isDigits(text) && (text.equals("0") || text.charAt(0) != '0');
    }

    // Reading. Columns count whole characters, so this uses code points.

    private int peek() {
        return index < text.length() ? text.codePointAt(index) : END;
    }

    private int bump() {
        int c = peek();
        if (c == END) {
            return END;
        }
        index += Character.charCount(c);
        if (c == '\n') {
            line++;
            column = 1;
        } else {
            column++;
        }
        return c;
    }

    private boolean eat(char c) {
        boolean found = peek() == c;
        if (found) {
            bump();
        }
        return found;
    }

    private static ConfigException error(int line, int column, String message) {
        return new ConfigException(line + ":" + column + ": " + message);
    }

    private ConfigException unexpected(String expected) {
        int c = peek();
        String found = c == END ? "end of file" : "`" + new String(Character.toChars(c)) + "`";
        return error(line, column, "expected " + expected + ", found " + found);
    }

    // Grammar

    /** Parses fields up to the end of the object, or of the file for the root. */
    private Config object() {
        boolean root = path.isEmpty();
        int end = root ? END : '}';
        Config object = new Config(new ArrayList<>(path));
        boolean needKey = false;
        while (true) {
            if (peek() == end && !needKey) {
                bump();
                return object;
            }

            int startLine = line;
            int startColumn = column;
            String key = key(root || needKey);
            enter(Config.quoteKey(key), startLine, startColumn);
            if (object.values.containsKey(key)) {
                String message = "`" + String.join(".", path) + "` appears twice";
                throw error(startLine, startColumn, message);
            }
            Object value;
            if (eat('{')) {
                needKey = false;
                value = object();
            } else if (eat('=')) {
                value = value();
                needKey = eat(';');
                if (!needKey && peek() != end) {
                    throw unexpected(root ? "`;`" : "`;` or `}`");
                }
            } else {
                throw unexpected("`=` or `{`");
            }
            path.remove(path.size() - 1);
            object.values.put(key, value);
        }
    }

    /** Goes one level deeper, to a part of the path that starts at a position. */
    private void enter(String shown, int startLine, int startColumn) {
        path.add(shown);
        if (path.size() > MAX_NESTING) {
            String message = "nested more than " + MAX_NESTING + " levels deep";
            throw error(startLine, startColumn, message);
        }
    }

    private String key(boolean onlyKey) {
        int startLine = line;
        int startColumn = column;
        if (peek() == '"') {
            String key = string();
            if (key.isEmpty()) {
                throw error(startLine, startColumn, "keys cannot be empty");
            }
            return key;
        }
        if (!isIdentStart(peek())) {
            throw unexpected(onlyKey ? "a key" : "a key or `}`");
        }
        int start = index;
        while (isIdentPart(peek())) {
            bump();
        }
        return text.substring(start, index);
    }

    private Object value() {
        if (!eat('[')) {
            return singleValue();
        }
        List<Object> items = new ArrayList<>();
        if (eat(']')) {
            return items;
        }
        // A list holds either objects or plain values.
        boolean objects = peek() == '{';
        while (true) {
            if (objects) {
                int startLine = line;
                int startColumn = column;
                if (!eat('{')) {
                    throw unexpected("`{`");
                }
                enter(String.valueOf(items.size()), startLine, startColumn);
                items.add(object());
                path.remove(path.size() - 1);
            } else if (peek() == '[') {
                throw error(line, column, "lists cannot be nested");
            } else {
                items.add(singleValue());
            }
            if (eat(']')) {
                return items;
            }
            if (!eat(',')) {
                throw unexpected("`,` or `]`");
            }
        }
    }

    private Object singleValue() {
        int c = peek();
        if (c == '"') {
            return string();
        }
        if (isDigit(c) || c == '-') {
            return number();
        }
        for (String word : new String[] {"true", "false"}) {
            if (text.startsWith(word, index)) {
                index += word.length();
                column += word.length();
                return word.equals("true");
            }
        }
        throw unexpected("a value");
    }

    private Object number() {
        int startColumn = column;
        int start = index;
        while (isNumberPart(peek())) {
            bump();
        }
        String number = text.substring(start, index);
        String digits = number.startsWith("-") ? number.substring(1) : number;

        int e = digits.indexOf('e');
        String exponent = e < 0 ? "0" : digits.substring(e + 1);
        String mantissa = e < 0 ? digits : digits.substring(0, e);
        int dot = mantissa.indexOf('.');
        String fraction = dot < 0 ? "0" : mantissa.substring(dot + 1);
        String whole = dot < 0 ? mantissa : mantissa.substring(0, dot);
        if (exponent.startsWith("-")) {
            exponent = exponent.substring(1);
        }
        boolean valid =
                isDigits(whole)
                        && (whole.equals("0") || !whole.startsWith("0"))
                        && isDigits(fraction)
                        && isDigits(exponent);
        if (!valid) {
            throw error(line, startColumn, "invalid number");
        }
        if (e >= 0 || dot >= 0) {
            if (!Double.isInfinite(Double.parseDouble(number))) {
                return new Config.FloatText(number);
            }
        } else if (whole.length() <= 20) {
            BigInteger value = new BigInteger(number);
            if (value.compareTo(MIN_INT) >= 0 && value.compareTo(MAX_INT) <= 0) {
                return value;
            }
        }
        throw error(line, startColumn, "number is out of range");
    }

    private static boolean isNumberPart(int c) {
        return isDigit(c)
                || (c >= 'a' && c <= 'z')
                || (c >= 'A' && c <= 'Z')
                || c == '.'
                || c == '-'
                || c == '+';
    }

    /** Parses a string whose opening quote is the next character. */
    private String string() {
        int startLine = line;
        int startColumn = column;
        bump();
        StringBuilder out = new StringBuilder();
        while (true) {
            int column = this.column;
            int c = bump();
            switch (c) {
                case END:
                    throw error(startLine, startColumn, "string is missing its closing `\"`");
                case '"':
                    return out.toString();
                case '\n':
                case '\r':
                case '\t':
                    throw error(startLine, column, "line breaks and tabs must be escaped");
                case '\\':
                    out.append(escape(startLine, column));
                    break;
                default:
                    out.appendCodePoint(c);
            }
        }
    }

    private char escape(int line, int column) {
        switch (bump()) {
            case '"':
                return '"';
            case '\\':
                return '\\';
            case 'n':
                return '\n';
            case 'r':
                return '\r';
            case 't':
                return '\t';
            default:
                throw error(line, column, "unknown escape");
        }
    }
}
