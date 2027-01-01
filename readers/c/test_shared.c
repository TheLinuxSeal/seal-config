/*
 * Runs the cases that all readers share. See readers/tests/README.md.
 *
 * Arguments: "invalid" files..., "valid" files..., "load" files...
 */
#include "sealconf.h"

#include <locale.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static int checks = 0;
static int failures = 0;

static void check(const char *name, const char *detail, const char *actual, const char *expected) {
    checks++;
    if (strcmp(actual, expected) != 0) {
        failures++;
        printf("FAILED %s %s\n  expected: %s\n  actual:   %s\n", name, detail, expected, actual);
    }
}

static char *read_file(const char *name, size_t *length) {
    FILE *file = fopen(name, "rb");
    if (!file) {
        perror(name);
        exit(2);
    }
    char *data = NULL;
    size_t used = 0;
    size_t got;
    do {
        data = realloc(data, used + 65537);
        if (!data) {
            exit(2);
        }
        got = fread(data + used, 1, 65536, file);
        used += got;
    } while (got > 0);
    fclose(file);
    data[used] = '\0';
    if (length) {
        *length = used;
    }
    /* Copy to the exact size, so that a memory checker sees any overrun. */
    char *exact = malloc(used + 1);
    if (!exact) {
        exit(2);
    }
    memcpy(exact, data, used + 1);
    free(data);
    return exact;
}

static char *sibling(const char *file, const char *extension) {
    char name[4096];
    size_t stem = strlen(file) - strlen(".slcfc");
    snprintf(name, sizeof(name), "%.*s%s", (int)stem, file, extension);
    return read_file(name, NULL);
}

/* Parses a copy without a zero byte after it, to catch reading past the end. */
static sealconf *parse_exact(const char *text, size_t length, sealconf_error *error) {
    char *copy = malloc(length ? length : 1);
    if (!copy) {
        exit(2);
    }
    memcpy(copy, text, length);
    sealconf *config = sealconf_parse(copy, length, error);
    free(copy);
    return config;
}

/* Text that grows, for results. */
static char result[65536];

static void add(const char *text) {
    strncat(result, text, sizeof(result) - strlen(result) - 1);
}

static void add_quoted(sealconf_string text) {
    add("\"");
    for (size_t i = 0; i < text.length; i++) {
        switch (text.data[i]) {
            case '"': add("\\\""); break;
            case '\\': add("\\\\"); break;
            case '\n': add("\\n"); break;
            case '\r': add("\\r"); break;
            case '\t': add("\\t"); break;
            default: {
                char one[2] = {text.data[i], '\0'};
                add(one);
            }
        }
    }
    add("\"");
}

static void add_signed(long long value) {
    char text[32];
    snprintf(text, sizeof(text), "%lld", value);
    add(text);
}

static void add_unsigned(unsigned long long value) {
    char text[32];
    snprintf(text, sizeof(text), "%llu", value);
    add(text);
}

static void add_f32(float value) {
    uint32_t bits;
    char text[32];
    memcpy(&bits, &value, sizeof(bits));
    snprintf(text, sizeof(text), "%08lx", (unsigned long)bits);
    add(text);
}

static void add_f64(double value) {
    uint64_t bits;
    char text[32];
    memcpy(&bits, &value, sizeof(bits));
    snprintf(text, sizeof(text), "%016llx", (unsigned long long)bits);
    add(text);
}

static void add_bool(bool value) {
    add(value ? "true" : "false");
}

static void add_keys(const sealconf *object) {
    add("[");
    for (size_t i = 0; i < sealconf_key_count(object); i++) {
        add(i ? "," : "");
        add_quoted(sealconf_key(object, i));
    }
    add("]");
}

/* Reads a type if `type` names it, as a value or a list. */
#define TRY(name, ctype, show)                                                                     \
    if (strcmp(type, #name) == 0) {                                                                \
        ctype value;                                                                               \
        ok = sealconf_get_##name(config, path, &value, &error);                                    \
        if (ok) {                                                                                  \
            show(value);                                                                           \
        }                                                                                          \
    } else if (strcmp(type, #name "[]") == 0) {                                                    \
        ctype *values;                                                                             \
        size_t count;                                                                              \
        ok = sealconf_get_##name##_list(config, path, &values, &count, &error);                    \
        if (ok) {                                                                                  \
            add("[");                                                                              \
            for (size_t i = 0; i < count; i++) {                                                   \
                add(i ? "," : "");                                                                 \
                show(values[i]);                                                                   \
            }                                                                                      \
            add("]");                                                                              \
            free(values);                                                                          \
        }                                                                                          \
    } else

static const char *run(const sealconf *config, const char *type, const char *path) {
    sealconf_error error;
    bool ok = true;
    result[0] = '\0';
    TRY(u8, uint8_t, add_unsigned)
    TRY(u16, uint16_t, add_unsigned)
    TRY(u32, uint32_t, add_unsigned)
    TRY(u64, uint64_t, add_unsigned)
    TRY(i8, int8_t, add_signed)
    TRY(i16, int16_t, add_signed)
    TRY(i32, int32_t, add_signed)
    TRY(i64, int64_t, add_signed)
    TRY(f32, float, add_f32)
    TRY(f64, double, add_f64)
    TRY(bool, bool, add_bool)
    TRY(string, sealconf_string, add_quoted)
    if (strcmp(type, "contains") == 0) {
        add_bool(sealconf_contains(config, path));
    } else if (strcmp(type, "object") == 0) {
        const sealconf *object = sealconf_get_object(config, path, &error);
        ok = object != NULL;
        if (ok) {
            add_keys(object);
        }
    } else if (strcmp(type, "object[]") == 0) {
        const sealconf **objects;
        size_t count;
        ok = sealconf_get_object_list(config, path, &objects, &count, &error);
        if (ok) {
            add("[");
            for (size_t i = 0; i < count; i++) {
                add(i ? "," : "");
                add_keys(objects[i]);
            }
            add("]");
            free(objects);
        }
    } else if (strcmp(type, "kind") == 0) {
        static const char *const names[] = {
            [SEALCONF_INT] = "int",       [SEALCONF_FLOAT] = "float", [SEALCONF_BOOL] = "bool",
            [SEALCONF_STRING] = "string", [SEALCONF_LIST] = "list",   [SEALCONF_OBJECT] = "object",
        };
        sealconf_kind kind;
        ok = sealconf_get_kind(config, path, &kind, &error);
        if (ok) {
            add(names[kind]);
        }
    } else if (strcmp(type, "length") == 0) {
        size_t length;
        ok = sealconf_get_length(config, path, &length, &error);
        if (ok) {
            add_unsigned(length);
        }
    } else {
        printf("unknown type %s\n", type);
        exit(2);
    }
    if (!ok) {
        add("error: ");
        add(error.message);
    }
    return result;
}

static void test_invalid(const char *file) {
    size_t length;
    char *text = read_file(file, &length);
    char *expected = sibling(file, ".expected");
    expected[strlen(expected) - 1] = '\0';
    sealconf_error error = {"no error"};
    sealconf_free(parse_exact(text, length, &error));
    check(file, "", error.message, expected);
    sealconf_free(parse_exact(text, length, NULL));
    free(text);
    free(expected);
}

static void test_valid(const char *file) {
    sealconf_error error;
    sealconf *config = sealconf_load(file, &error);
    if (!config) {
        check(file, "", error.message, "");
        return;
    }
    char *lines = sibling(file, ".get");
    char *line = lines;
    while (*line) {
        char *path = strchr(line, '\t');
        *path++ = '\0';
        char *expected = strchr(path, '\t');
        *expected++ = '\0';
        char *end = strchr(expected, '\n');
        *end = '\0';
        char detail[1024];
        snprintf(detail, sizeof(detail), "%s %s", line, path);
        check(file, detail, run(config, line, path), expected);
        line = end + 1;
    }
    free(lines);
    sealconf_free(config);
}

static void test_load(const char *file) {
    size_t length;
    char *text = read_file(file, &length);
    sealconf_error error = {""};
    sealconf *config = parse_exact(text, length, &error);
    check(file, "", error.message, "");
    char hash[65] = "";
    sealconf_source_hash(text, length, hash, &error);
    char expected[65] = "";
    memcpy(expected, strchr(text, '\n') - 64, 64);
    check(file, "hash", hash, expected);
    sealconf_free(config);
    free(text);
}

#define HEADER "//sealconf 1 0000000000000000000000000000000000000000000000000000000000000000\n"

static void test_other(void) {
    sealconf_error error;
    const char text[] = HEADER "a{b{c=1}}\"z\\n\"=2";
    sealconf *config = sealconf_parse(text, sizeof(text) - 1, &error);
    const sealconf *b = sealconf_get_object(sealconf_get_object(config, "a", NULL), "b", NULL);
    bool out;
    sealconf_get_bool(b, "c", &out, &error);
    check("nested path", "", error.message, "`a.b.c` should be bool, but is a number");

    char *quoted = sealconf_quote_key("z\n");
    check("quote_key", "", quoted, "\"z\\n\"");
    check("quote_key", "path", run(config, "u8", quoted), "2");
    free(quoted);
    quoted = sealconf_quote_key("plain_1");
    check("quote_key", "plain", quoted, "plain_1");
    free(quoted);

    /* Longer than the space on the stack for paths, and than a message. */
    char path[2001];
    memset(path, 'x', 2000);
    path[0] = '"';
    path[1999] = '"';
    path[2000] = '\0';
    check("long path", "", sealconf_contains(config, path) ? "found" : "missing", "missing");
    for (size_t i = 0; i + 1 < 2000; i += 2) {
        memcpy(path + i, "\xC3\xA9", 2);
    }
    sealconf_get_bool(config, path, &out, &error);
    /* A backquote and a quote, then whole characters only. */
    check("long message", "", strlen(error.message) == 510 ? "whole" : "cut badly", "whole");
    sealconf_free(config);
    sealconf_free(NULL);

    const char bad[] = "a\xff";
    sealconf_parse(bad, 2, &error);
    check("invalid UTF-8", "", error.message, "file is not valid UTF-8");
    sealconf_load("no/such/file.slcfc", &error);
    check("missing file", "",
          strncmp(error.message, "no/such/file.slcfc: ", 20) == 0 ? "ok" : error.message, "ok");
    sealconf_load(".", &error);
    check("folder", "", strncmp(error.message, ".: ", 3) == 0 ? "ok" : error.message, "ok");
}

int main(int argc, char **argv) {
    /* Set to test a language that writes 0,5 instead of 0.5. */
    const char *locale = getenv("TEST_LOCALE");
    if (locale && (!setlocale(LC_ALL, locale) || strcmp(localeconv()->decimal_point, ",") != 0)) {
        printf("locale %s is not usable\n", locale);
        return 2;
    }
    const char *mode = "";
    for (int i = 1; i < argc; i++) {
        const char *arg = argv[i];
        if (strcmp(arg, "invalid") == 0 || strcmp(arg, "valid") == 0 || strcmp(arg, "load") == 0) {
            mode = arg;
        } else if (strcmp(mode, "invalid") == 0) {
            test_invalid(arg);
        } else if (strcmp(mode, "valid") == 0) {
            test_valid(arg);
        } else {
            test_load(arg);
        }
    }
    test_other();
    printf("%d checks, %d failures\n", checks, failures);
    return failures ? 1 : 0;
}
