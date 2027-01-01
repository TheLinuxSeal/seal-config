import java.io.IOException;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.List;
import java.util.Locale;
import java.util.function.Function;
import java.util.stream.Collectors;
import java.util.stream.Stream;
import sealconf.Config;
import sealconf.ConfigException;

/** Runs the cases that all readers share. See readers/tests/README.md. */
public final class SharedTest {
    private static int checks = 0;
    private static int failures = 0;

    /** Arguments: the shared test folder, then other compiled files that must load. */
    public static void main(String[] args) throws IOException {
        Path root = Path.of(args[0]);
        for (Path file : files(root.resolve("invalid"))) {
            String expected = Files.readString(sibling(file, ".expected"));
            String actual;
            try {
                Config.parse(Files.readString(file));
                actual = "no error";
            } catch (ConfigException e) {
                actual = e.getMessage();
            }
            check(file.toString(), actual, expected.substring(0, expected.length() - 1));
        }
        for (Path file : files(root.resolve("valid"))) {
            Config config = Config.load(file);
            for (String line : Files.readString(sibling(file, ".get")).split("\n")) {
                String[] parts = line.split("\t", -1);
                String actual;
                try {
                    actual = run(config, parts[0], parts[1]);
                } catch (ConfigException e) {
                    actual = "error: " + e.getMessage();
                }
                check(file + ": " + parts[0] + " " + parts[1], actual, parts[2]);
            }
        }
        for (int i = 1; i < args.length; i++) {
            String text = Files.readString(Path.of(args[i]));
            Config.parse(text);
            String hash = text.substring(text.indexOf('\n') - 64, text.indexOf('\n'));
            check(args[i], Config.sourceHash(text), hash);
        }
        nestedObjects();
        System.out.println(checks + " checks, " + failures + " failures");
        System.exit(failures == 0 ? 0 : 1);
    }

    private static void nestedObjects() throws IOException {
        Config config = Config.parse("//sealconf 1 " + "0".repeat(64) + "\na{b{c=1}}");
        Config b = config.getObject("a").getObject("b");
        try {
            b.getBool("c");
            check("nested path", "no error", "");
        } catch (ConfigException e) {
            check("nested path", e.getMessage(), "`a.b.c` should be bool, but is a number");
        }
        Path file = Files.createTempFile("sealconf", ".slcfc");
        try {
            Files.write(file, new byte[] {'a', (byte) 0xff});
            Config.load(file);
            check("invalid UTF-8", "no error", "");
        } catch (ConfigException e) {
            check("invalid UTF-8", e.getMessage(), file + ": file is not valid UTF-8");
        } finally {
            Files.delete(file);
        }
    }

    private static void check(String name, String actual, String expected) {
        checks++;
        if (!actual.equals(expected)) {
            failures++;
            System.out.println("FAILED " + name);
            System.out.println("  expected: " + expected);
            System.out.println("  actual:   " + actual);
        }
    }

    private static List<Path> files(Path dir) throws IOException {
        try (Stream<Path> files = Files.list(dir)) {
            List<Path> found =
                    files.filter(file -> file.toString().endsWith(".slcfc"))
                            .sorted()
                            .collect(Collectors.toList());
            if (found.isEmpty()) {
                throw new IOException("no cases in " + dir);
            }
            return found;
        }
    }

    private static Path sibling(Path file, String extension) {
        String name = file.getFileName().toString().replace(".slcfc", extension);
        return file.resolveSibling(name);
    }

    private static String quote(String text) {
        // A key that is not an identifier is always quoted.
        return "\"" + Config.quoteKey(" " + text).substring(2);
    }

    private static <T> String list(Iterable<T> items, Function<T, String> show) {
        StringBuilder out = new StringBuilder();
        for (T item : items) {
            out.append(out.length() == 0 ? "" : ",").append(show.apply(item));
        }
        return "[" + out + "]";
    }

    private static String showKeys(Config object) {
        return list(object.keys(), SharedTest::quote);
    }

    private static String bits(float value) {
        return String.format("%08x", Float.floatToRawIntBits(value));
    }

    private static String bits(double value) {
        return String.format("%016x", Double.doubleToRawLongBits(value));
    }

    private static String run(Config config, String type, String path) {
        switch (type) {
            case "u8":
                return String.valueOf(config.getU8(path));
            case "u16":
                return String.valueOf(config.getU16(path));
            case "u32":
                return String.valueOf(config.getU32(path));
            case "u64":
                return String.valueOf(config.getU64(path));
            case "i8":
                return String.valueOf(config.getI8(path));
            case "i16":
                return String.valueOf(config.getI16(path));
            case "i32":
                return String.valueOf(config.getI32(path));
            case "i64":
                return String.valueOf(config.getI64(path));
            case "f32":
                return bits(config.getF32(path));
            case "f64":
                return bits(config.getF64(path));
            case "bool":
                return String.valueOf(config.getBool(path));
            case "string":
                return quote(config.getString(path));
            case "u8[]":
                return list(config.getU8List(path), String::valueOf);
            case "u16[]":
                return list(config.getU16List(path), String::valueOf);
            case "u32[]":
                return list(config.getU32List(path), String::valueOf);
            case "u64[]":
                return list(config.getU64List(path), String::valueOf);
            case "i8[]":
                return list(config.getI8List(path), String::valueOf);
            case "i16[]":
                return list(config.getI16List(path), String::valueOf);
            case "i32[]":
                return list(config.getI32List(path), String::valueOf);
            case "i64[]":
                return list(config.getI64List(path), String::valueOf);
            case "f32[]":
                return list(config.getF32List(path), SharedTest::bits);
            case "f64[]":
                return list(config.getF64List(path), SharedTest::bits);
            case "bool[]":
                return list(config.getBoolList(path), String::valueOf);
            case "string[]":
                return list(config.getStringList(path), SharedTest::quote);
            case "object":
                return showKeys(config.getObject(path));
            case "object[]":
                return list(config.getObjectList(path), SharedTest::showKeys);
            case "kind":
                return config.kind(path).name().toLowerCase(Locale.ROOT);
            case "length":
                return String.valueOf(config.length(path));
            case "contains":
                return String.valueOf(config.contains(path));
            default:
                throw new IllegalArgumentException("unknown type " + type);
        }
    }
}
