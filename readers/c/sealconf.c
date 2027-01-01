/* Copyright (c) 2026 TheLinuxSeal. SPDX-License-Identifier: MIT. See sealconf.h for the license. */

#include "sealconf.h"

#include <errno.h>
#include <float.h>
#include <locale.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

/* The compiler never nests objects deeper than this. */
#define MAX_NESTING 128

typedef sealconf_string String;

/* ---- Memory: everything in a config is in one arena, freed all at once ---- */

typedef union MaxAlign {
    void *pointer;
    long long integer;
    double number;
    long double long_number;
} MaxAlign;

typedef struct Block {
    struct Block *next;
    size_t used;
    size_t size;
    MaxAlign data[];
} Block;

typedef struct Arena {
    Block *blocks;
} Arena;

#define BLOCK_SIZE ((size_t)16 * 1024)

/* Returns NULL if memory runs out. */
static void *arena_alloc(Arena *arena, size_t count, size_t size) {
    if (size != 0 && count > (SIZE_MAX / 4) / size) {
        return NULL;
    }
    size_t bytes = count * size;
    bytes = (bytes + sizeof(MaxAlign) - 1) / sizeof(MaxAlign) * sizeof(MaxAlign);

    Block *current = arena->blocks;
    if (!current || current->size - current->used < bytes) {
        size_t capacity = bytes > BLOCK_SIZE ? bytes : BLOCK_SIZE;
        current = malloc(sizeof(Block) + capacity);
        if (!current) {
            return NULL;
        }
        current->used = 0;
        current->size = capacity;
        current->next = arena->blocks;
        arena->blocks = current;
    }
    void *result = (char *)current->data + current->used;
    current->used += bytes;
    return result;
}

static void arena_free(Arena *arena) {
    Block *current = arena->blocks;
    while (current) {
        Block *next = current->next;
        free(current);
        current = next;
    }
    arena->blocks = NULL;
}

/* ---- Messages ---- */

/* Builds a message in a sealconf_error, cutting it short if it is too long. */
typedef struct Writer {
    char *out;
    size_t length;
    size_t capacity;
} Writer;

static Writer write_to(sealconf_error *error) {
    Writer w = {NULL, 0, 0};
    if (error) {
        w.out = error->message;
        w.capacity = sizeof(error->message) - 1;
        w.out[0] = '\0';
    }
    return w;
}

static void put(Writer *w, const char *text, size_t length) {
    if (w->length == w->capacity) {
        return;
    }
    size_t space = w->capacity - w->length;
    size_t copied = length;
    if (length > space) {
        copied = space;
        /* Do not leave part of a character at the end. */
        while (copied > 0 && ((unsigned char)text[copied] & 0xC0) == 0x80) {
            copied--;
        }
    }
    memcpy(w->out + w->length, text, copied);
    w->out[w->length + copied] = '\0';
    /* Once something has been cut, nothing more may follow. */
    w->length = copied < length ? w->capacity : w->length + copied;
}

static void put_text(Writer *w, const char *text) {
    put(w, text, strlen(text));
}

static void put_number(Writer *w, bool negative, uint64_t magnitude) {
    char digits[24];
    size_t start = sizeof(digits);
    do {
        digits[--start] = (char)('0' + magnitude % 10);
        magnitude /= 10;
    } while (magnitude != 0);
    if (negative) {
        digits[--start] = '-';
    }
    put(w, digits + start, sizeof(digits) - start);
}

static bool is_digit(int c) {
    return c >= '0' && c <= '9';
}

static bool is_ident_start(int c) {
    return (c >= 'a' && c <= 'z') || (c >= 'A' && c <= 'Z') || c == '_';
}

static bool is_ident(String text) {
    if (text.length == 0 || !is_ident_start(text.data[0])) {
        return false;
    }
    for (size_t i = 1; i < text.length; i++) {
        if (!is_ident_start(text.data[i]) && !is_digit(text.data[i])) {
            return false;
        }
    }
    return true;
}

/* The letter after the backslash that escapes this character, or 0. */
static char escape_letter(char c) {
    switch (c) {
        case '"': return '"';
        case '\\': return '\\';
        case '\n': return 'n';
        case '\r': return 'r';
        case '\t': return 't';
        default: return 0;
    }
}

static void put_quoted(Writer *w, String text) {
    put(w, "\"", 1);
    size_t start = 0;
    for (size_t i = 0; i < text.length; i++) {
        char letter = escape_letter(text.data[i]);
        if (letter) {
            char escape[2] = {'\\', letter};
            put(w, text.data + start, i - start);
            put(w, escape, 2);
            start = i + 1;
        }
    }
    put(w, text.data + start, text.length - start);
    put(w, "\"", 1);
}

static void put_key(Writer *w, String key) {
    if (is_ident(key)) {
        put(w, key.data, key.length);
    } else {
        put_quoted(w, key);
    }
}

/* ---- Data ---- */

typedef struct Value Value;

struct Value {
    sealconf_kind kind;
    union {
        struct {
            uint64_t magnitude;
            bool negative;
        } integer;
        /* Both are rounded straight from the text. `single` may be infinite. */
        struct {
            double number;
            float single;
            String text;
        } floating;
        bool boolean;
        String text;
        struct {
            Value *items;
            size_t count;
        } list;
        const sealconf *object;
    } as;
};

typedef struct Entry {
    String key;
    size_t hash;
    Value value;
} Entry;

struct sealconf {
    /* Only the root has an arena; it holds everything, including the root. */
    Arena arena;
    /* Where this object is, for error messages. */
    const sealconf *parent;
    String name;
    /* For an item of a list. `name` is then the name of the list. */
    bool is_item;
    size_t item;

    Entry *entries;
    size_t count;
    size_t capacity;
    /* A hash table of indexes into `entries` plus one; 0 is an empty slot. */
    size_t *slots;
    size_t slot_count;
};

static size_t hash_key(String key) {
    uint64_t hash = 14695981039346656037u;
    for (size_t i = 0; i < key.length; i++) {
        hash = (hash ^ (unsigned char)key.data[i]) * 1099511628211u;
    }
    return (size_t)(hash ^ (hash >> 32));
}

static const Value *find_key(const sealconf *object, String key) {
    if (object->slot_count == 0) {
        return NULL;
    }
    size_t hash = hash_key(key);
    size_t mask = object->slot_count - 1;
    for (size_t slot = hash & mask; object->slots[slot] != 0; slot = (slot + 1) & mask) {
        const Entry *entry = &object->entries[object->slots[slot] - 1];
        if (entry->hash == hash && entry->key.length == key.length
            && memcmp(entry->key.data, key.data, key.length) == 0) {
            return &entry->value;
        }
    }
    return NULL;
}

static void fill_slot(sealconf *object, size_t index) {
    size_t mask = object->slot_count - 1;
    size_t slot = object->entries[index].hash & mask;
    while (object->slots[slot] != 0) {
        slot = (slot + 1) & mask;
    }
    object->slots[slot] = index + 1;
}

/* Adds a key that is not there yet. Returns false if memory runs out. */
static bool add_entry(Arena *arena, sealconf *object, String key, Value value) {
    if (object->count == object->capacity) {
        size_t capacity = object->capacity ? object->capacity * 2 : 4;
        size_t slot_count = capacity * 2;
        Entry *entries = arena_alloc(arena, capacity, sizeof(Entry));
        size_t *slots = arena_alloc(arena, slot_count, sizeof(size_t));
        if (!entries || !slots) {
            return false;
        }
        if (object->count > 0) {
            memcpy(entries, object->entries, object->count * sizeof(Entry));
        }
        memset(slots, 0, slot_count * sizeof(size_t));
        object->entries = entries;
        object->capacity = capacity;
        object->slots = slots;
        object->slot_count = slot_count;
        for (size_t i = 0; i < object->count; i++) {
            fill_slot(object, i);
        }
    }
    Entry *entry = &object->entries[object->count];
    entry->key = key;
    entry->hash = hash_key(key);
    entry->value = value;
    fill_slot(object, object->count);
    object->count++;
    return true;
}

/* Writes an object's path from the root. Returns whether it wrote anything. */
static bool put_object_path(Writer *w, const sealconf *object) {
    if (!object->parent) {
        return false;
    }
    /* At most MAX_NESTING levels deep. */
    if (put_object_path(w, object->parent)) {
        put(w, ".", 1);
    }
    put_key(w, object->name);
    if (object->is_item) {
        put(w, ".", 1);
        put_number(w, false, object->item);
    }
    return true;
}

/* ---- Parser ---- */

#define END (-1)

typedef struct Parser {
    const char *text;
    size_t length;
    size_t index;
    /* Where line 2, the body, starts. */
    size_t body;
    Arena *arena;
    sealconf_error *error;
} Parser;

static int peek(const Parser *p) {
    return p->index < p->length ? (unsigned char)p->text[p->index] : END;
}

static bool eat(Parser *p, char c) {
    bool found = peek(p) == (unsigned char)c;
    if (found) {
        p->index++;
    }
    return found;
}

/* Starts a message about a position. Columns count characters, not bytes. */
static Writer error_at(const Parser *p, size_t index) {
    uint64_t column = 1;
    for (size_t i = p->body; i < index; i++) {
        column += ((unsigned char)p->text[i] & 0xC0) != 0x80;
    }
    Writer w = write_to(p->error);
    /* Line breaks are never allowed, so the body is always line 2. */
    put_text(&w, "2:");
    put_number(&w, false, column);
    put_text(&w, ": ");
    return w;
}

/* The functions that report errors return false, so that callers can too. */

static bool fail_at(const Parser *p, size_t index, const char *message) {
    Writer w = error_at(p, index);
    put_text(&w, message);
    return false;
}

static bool out_of_memory(sealconf_error *error) {
    Writer w = write_to(error);
    put_text(&w, "out of memory");
    return false;
}

static bool unexpected(const Parser *p, const char *expected) {
    Writer w = error_at(p, p->index);
    put_text(&w, "expected ");
    put_text(&w, expected);
    put_text(&w, ", found ");
    if (peek(p) == END) {
        put_text(&w, "end of file");
        return false;
    }
    size_t end = p->index + 1;
    while (end < p->length && ((unsigned char)p->text[end] & 0xC0) == 0x80) {
        end++;
    }
    put_text(&w, "`");
    put(&w, p->text + p->index, end - p->index);
    put_text(&w, "`");
    return false;
}

typedef enum StringError { STRING_OK, STRING_UNCLOSED, STRING_CONTROL, STRING_ESCAPE } StringError;

/*
 * Reads the string whose opening quote is at `*index`, and moves past it. Writes
 * its content to `out`, which needs as much space as there is text left. On an
 * error, `*index` is where the problem is.
 */
static StringError unescape(const char *text, size_t length, size_t *index, char *out,
                            size_t *out_length) {
    size_t start = *index;
    size_t written = 0;
    for (size_t i = start + 1; i < length; i++) {
        char c = text[i];
        if (c == '"') {
            *index = i + 1;
            *out_length = written;
            return STRING_OK;
        }
        if (c == '\n' || c == '\r' || c == '\t') {
            *index = i;
            return STRING_CONTROL;
        }
        if (c == '\\') {
            switch (i + 1 < length ? text[i + 1] : 0) {
                case '"': c = '"'; break;
                case '\\': c = '\\'; break;
                case 'n': c = '\n'; break;
                case 'r': c = '\r'; break;
                case 't': c = '\t'; break;
                default: *index = i; return STRING_ESCAPE;
            }
            i++;
        }
        out[written++] = c;
    }
    *index = start;
    return STRING_UNCLOSED;
}

static bool parse_string(Parser *p, String *out) {
    /* Find the end first, to know how much space is needed at most. */
    size_t end = p->index + 1;
    while (end < p->length && p->text[end] != '"') {
        end += p->text[end] == '\\' ? 2 : 1;
    }
    end = end < p->length ? end : p->length;
    char *data = arena_alloc(p->arena, end - p->index + 1, 1);
    if (!data) {
        return out_of_memory(p->error);
    }
    size_t index = p->index;
    size_t length = 0;
    switch (unescape(p->text, p->length, &index, data, &length)) {
        case STRING_OK: break;
        case STRING_UNCLOSED: return fail_at(p, index, "string is missing its closing `\"`");
        case STRING_CONTROL: return fail_at(p, index, "line breaks and tabs must be escaped");
        case STRING_ESCAPE: return fail_at(p, index, "unknown escape");
    }
    data[length] = '\0';
    out->data = data;
    out->length = length;
    p->index = index;
    return true;
}

static bool copy_text(Parser *p, size_t start, size_t end, String *out) {
    char *data = arena_alloc(p->arena, end - start + 1, 1);
    if (!data) {
        return out_of_memory(p->error);
    }
    memcpy(data, p->text + start, end - start);
    data[end - start] = '\0';
    out->data = data;
    out->length = end - start;
    return true;
}

/* Skips digits. Returns whether there were any. */
static bool skip_digits(const char *text, size_t end, size_t *index) {
    size_t start = *index;
    while (*index < end && is_digit(text[*index])) {
        (*index)++;
    }
    return *index > start;
}

/* Converts a float whose form has been checked. */
static bool parse_float(Parser *p, size_t start, Value *out) {
    String text;
    if (!copy_text(p, start, p->index, &text)) {
        return false;
    }
    /* strtod expects the decimal point of the current locale. */
    const char *point = localeconv()->decimal_point;
    const char *dot = strchr(text.data, '.');
    const char *converted = text.data;
    char *copy = NULL;
    if (dot && strcmp(point, ".") != 0) {
        size_t before = (size_t)(dot - text.data);
        size_t point_length = strlen(point);
        copy = malloc(text.length + point_length + 1);
        if (!copy) {
            return out_of_memory(p->error);
        }
        memcpy(copy, text.data, before);
        memcpy(copy + before, point, point_length);
        memcpy(copy + before + point_length, dot + 1, text.length - before);
        converted = copy;
    }
    double number = strtod(converted, NULL);
    float single = strtof(converted, NULL);
    free(copy);
    if (number > DBL_MAX || number < -DBL_MAX) {
        return fail_at(p, start, "number is out of range");
    }
    out->kind = SEALCONF_FLOAT;
    out->as.floating.number = number;
    out->as.floating.single = single;
    out->as.floating.text = text;
    return true;
}

static bool parse_number(Parser *p, Value *out) {
    const char *text = p->text;
    size_t start = p->index;
    size_t end = start;
    while (end < p->length
           && (is_digit(text[end]) || (is_ident_start(text[end]) && text[end] != '_')
               || text[end] == '.' || text[end] == '-' || text[end] == '+')) {
        end++;
    }
    p->index = end;

    size_t i = start;
    bool negative = text[i] == '-';
    i += negative;
    size_t digits = i;
    bool valid = skip_digits(text, end, &i) && (text[digits] != '0' || i == digits + 1);
    size_t digits_end = i;
    bool is_float = false;
    if (valid && i < end && text[i] == '.') {
        is_float = true;
        i++;
        valid = skip_digits(text, end, &i);
    }
    if (valid && i < end && text[i] == 'e') {
        is_float = true;
        i++;
        i += i < end && text[i] == '-';
        valid = skip_digits(text, end, &i);
    }
    if (!valid || i != end) {
        return fail_at(p, start, "invalid number");
    }
    if (is_float) {
        return parse_float(p, start, out);
    }

    uint64_t magnitude = 0;
    uint64_t limit = negative ? (uint64_t)INT64_MAX + 1 : UINT64_MAX;
    for (i = digits; i < digits_end; i++) {
        uint64_t digit = (uint64_t)(text[i] - '0');
        if (magnitude > (limit - digit) / 10) {
            return fail_at(p, start, "number is out of range");
        }
        magnitude = magnitude * 10 + digit;
    }
    out->kind = SEALCONF_INT;
    out->as.integer.magnitude = magnitude;
    out->as.integer.negative = negative && magnitude != 0;
    return true;
}

static bool eat_word(Parser *p, const char *word) {
    size_t length = strlen(word);
    if (p->length - p->index < length || memcmp(p->text + p->index, word, length) != 0) {
        return false;
    }
    p->index += length;
    return true;
}

static bool parse_single_value(Parser *p, Value *out) {
    int c = peek(p);
    if (c == '"') {
        out->kind = SEALCONF_STRING;
        return parse_string(p, &out->as.text);
    }
    if (is_digit(c) || c == '-') {
        return parse_number(p, out);
    }
    out->kind = SEALCONF_BOOL;
    if (eat_word(p, "true")) {
        out->as.boolean = true;
        return true;
    }
    if (eat_word(p, "false")) {
        out->as.boolean = false;
        return true;
    }
    return unexpected(p, "a value");
}

static bool parse_object(Parser *p, sealconf *object, int depth);

/* Parses the object after a `{`. `depth` is the number of keys and items before it. */
static bool parse_child(Parser *p, sealconf child, int depth, Value *out) {
    sealconf *object = arena_alloc(p->arena, 1, sizeof(sealconf));
    if (!object) {
        return out_of_memory(p->error);
    }
    *object = child;
    out->kind = SEALCONF_OBJECT;
    out->as.object = object;
    return parse_object(p, object, depth);
}

/* Parses an item of a list of objects. */
static bool parse_item(Parser *p, const sealconf *parent, String key, size_t index, int depth,
                       Value *out) {
    size_t start = p->index;
    if (!eat(p, '{')) {
        return unexpected(p, "`{`");
    }
    if (depth > MAX_NESTING) {
        return fail_at(p, start, "nested more than 128 levels deep");
    }
    sealconf child = {.parent = parent, .name = key, .is_item = true, .item = index};
    return parse_child(p, child, depth, out);
}

/* Parses the value of a key that is inside `parent`, `depth` levels deep. */
static bool parse_value(Parser *p, const sealconf *parent, String key, int depth, Value *out) {
    if (!eat(p, '[')) {
        return parse_single_value(p, out);
    }
    Value *items = NULL;
    size_t count = 0;
    size_t capacity = 0;
    if (!eat(p, ']')) {
        /* A list holds either objects or plain values. */
        bool objects = peek(p) == '{';
        do {
            if (!objects && peek(p) == '[') {
                return fail_at(p, p->index, "lists cannot be nested");
            }
            Value item;
            if (objects ? !parse_item(p, parent, key, count, depth + 2, &item)
                        : !parse_single_value(p, &item)) {
                return false;
            }
            if (count == capacity) {
                capacity = capacity ? capacity * 2 : 4;
                Value *grown = arena_alloc(p->arena, capacity, sizeof(Value));
                if (!grown) {
                    return out_of_memory(p->error);
                }
                if (count > 0) {
                    memcpy(grown, items, count * sizeof(Value));
                }
                items = grown;
            }
            items[count++] = item;
        } while (eat(p, ','));
        if (!eat(p, ']')) {
            return unexpected(p, "`,` or `]`");
        }
    }
    out->kind = SEALCONF_LIST;
    out->as.list.items = items;
    out->as.list.count = count;
    return true;
}

static bool parse_key(Parser *p, bool only_key, String *out) {
    size_t start = p->index;
    if (peek(p) == '"') {
        if (!parse_string(p, out)) {
            return false;
        }
        return out->length > 0 || fail_at(p, start, "keys cannot be empty");
    }
    if (!is_ident_start(peek(p))) {
        return unexpected(p, only_key ? "a key" : "a key or `}`");
    }
    while (is_ident_start(peek(p)) || is_digit(peek(p))) {
        p->index++;
    }
    return copy_text(p, start, p->index, out);
}

/*
 * Parses fields up to the end of the object, or of the file for the root. `depth`
 * is the number of keys and items that lead to the object.
 */
static bool parse_object(Parser *p, sealconf *object, int depth) {
    bool root = depth == 0;
    int end = root ? END : '}';
    bool need_key = false;
    for (;;) {
        if (peek(p) == end && !need_key) {
            p->index += !root;
            return true;
        }

        size_t start = p->index;
        String key;
        if (!parse_key(p, root || need_key, &key)) {
            return false;
        }
        if (depth == MAX_NESTING) {
            return fail_at(p, start, "nested more than 128 levels deep");
        }
        if (find_key(object, key)) {
            Writer w = error_at(p, start);
            put_text(&w, "`");
            if (put_object_path(&w, object)) {
                put_text(&w, ".");
            }
            put_key(&w, key);
            put_text(&w, "` appears twice");
            return false;
        }
        Value value;
        if (eat(p, '{')) {
            need_key = false;
            sealconf child = {.parent = object, .name = key};
            if (!parse_child(p, child, depth + 1, &value)) {
                return false;
            }
        } else if (eat(p, '=')) {
            if (!parse_value(p, object, key, depth, &value)) {
                return false;
            }
            need_key = eat(p, ';');
            if (!need_key && peek(p) != end) {
                return unexpected(p, root ? "`;`" : "`;` or `}`");
            }
        } else {
            return unexpected(p, "`=` or `{`");
        }
        if (!add_entry(p->arena, object, key, value)) {
            return out_of_memory(p->error);
        }
    }
}

/* Checks for valid UTF-8, as the other readers get from their languages. */
static bool is_utf8(const char *text, size_t length) {
    size_t i = 0;
    while (i < length) {
        unsigned char c = (unsigned char)text[i++];
        if (c < 0x80) {
            continue;
        }
        size_t more;
        uint32_t code;
        uint32_t min;
        if (c >= 0xC2 && c <= 0xDF) {
            more = 1, code = c & 0x1Fu, min = 0x80;
        } else if (c >= 0xE0 && c <= 0xEF) {
            more = 2, code = c & 0x0Fu, min = 0x800;
        } else if (c >= 0xF0 && c <= 0xF4) {
            more = 3, code = c & 0x07u, min = 0x10000;
        } else {
            return false;
        }
        if (length - i < more) {
            return false;
        }
        for (; more > 0; more--) {
            unsigned char next = (unsigned char)text[i++];
            if ((next & 0xC0) != 0x80) {
                return false;
            }
            code = code << 6 | (next & 0x3Fu);
        }
        if (code < min || code > 0x10FFFF || (code >= 0xD800 && code <= 0xDFFF)) {
            return false;
        }
    }
    return true;
}

/* Checks the header. Finds the hash, and where the body starts. */
static bool parse_header(const char *text, size_t length, const char **hash, size_t *body,
                         sealconf_error *error) {
    static const char prefix[] = "//sealconf ";
    size_t i = sizeof(prefix) - 1;
    const char *line_end = length > 0 ? memchr(text, '\n', length) : NULL;
    size_t end = line_end ? (size_t)(line_end - text) : 0;
    size_t version = i;
    if (end > i && memcmp(text, prefix, i) == 0 && skip_digits(text, end, &i) && i < end
        && text[i] == ' ') {
        if (i - version != 1 || text[version] != '0' + SEALCONF_FORMAT_VERSION) {
            Writer w = write_to(error);
            put_text(&w, "1:1: unsupported format version ");
            put(&w, text + version, i - version);
            return false;
        }
        size_t start = ++i;
        while (i < end && (is_digit(text[i]) || (text[i] >= 'a' && text[i] <= 'f'))) {
            i++;
        }
        if (i == end && end - start == 64) {
            *hash = text + start;
            *body = end + 1;
            return true;
        }
    }
    Writer w = write_to(error);
    put_text(&w, "1:1: not a compiled Seal Config file");
    return false;
}

sealconf *sealconf_parse(const char *text, size_t length, sealconf_error *error) {
    const char *hash;
    size_t body;
    if (!is_utf8(text, length)) {
        Writer w = write_to(error);
        put_text(&w, "file is not valid UTF-8");
        return NULL;
    }
    if (!parse_header(text, length, &hash, &body, error)) {
        return NULL;
    }
    Arena arena = {NULL};
    sealconf *root = arena_alloc(&arena, 1, sizeof(sealconf));
    if (!root) {
        out_of_memory(error);
        return NULL;
    }
    memset(root, 0, sizeof(*root));
    Parser p = {text, length, body, body, &arena, error};
    if (!parse_object(&p, root, 0)) {
        arena_free(&arena);
        return NULL;
    }
    root->arena = arena;
    return root;
}

void sealconf_free(sealconf *config) {
    if (config) {
        /* The config is inside its own arena, so move the arena out first. */
        Arena arena = config->arena;
        arena_free(&arena);
    }
}

/* Reads a whole file. Returns NULL with a reason on failure. */
static char *read_file(const char *file, size_t *length, const char **reason) {
    errno = 0;
    FILE *stream = fopen(file, "rb");
    if (!stream) {
        *reason = errno ? strerror(errno) : "cannot open the file";
        return NULL;
    }
    size_t capacity = 16 * 1024;
    size_t used = 0;
    char *data = malloc(capacity);
    *reason = data ? NULL : "out of memory";
    while (!*reason) {
        used += fread(data + used, 1, capacity - used, stream);
        if (ferror(stream)) {
            *reason = errno ? strerror(errno) : "cannot read the file";
        } else if (used < capacity) {
            break;
        } else {
            char *grown = capacity <= SIZE_MAX / 2 ? malloc(capacity * 2) : NULL;
            if (!grown) {
                *reason = "out of memory";
                break;
            }
            memcpy(grown, data, used);
            free(data);
            data = grown;
            capacity *= 2;
        }
    }
    fclose(stream);
    if (*reason) {
        free(data);
        return NULL;
    }
    *length = used;
    return data;
}

sealconf *sealconf_load(const char *file, sealconf_error *error) {
    size_t length = 0;
    const char *reason;
    char *text = read_file(file, &length, &reason);
    sealconf_error inner;
    if (text) {
        sealconf *config = sealconf_parse(text, length, &inner);
        free(text);
        if (config) {
            return config;
        }
        reason = inner.message;
    }
    Writer w = write_to(error);
    put_text(&w, file);
    put_text(&w, ": ");
    put_text(&w, reason);
    return NULL;
}

bool sealconf_source_hash(const char *text, size_t length, char out[65], sealconf_error *error) {
    const char *hash;
    size_t body;
    if (!parse_header(text, length, &hash, &body, error)) {
        return false;
    }
    memcpy(out, hash, 64);
    out[64] = '\0';
    return true;
}

/* ---- Paths ---- */

/* Goes through the keys of a path without allocating one by one. */
typedef struct PathReader {
    const char *path;
    size_t length;
    size_t index;
    /* Space for a key with escapes. */
    char *buffer;
} PathReader;

typedef enum Step { STEP_KEY, STEP_LAST_KEY, STEP_INVALID } Step;

static Step next_key(PathReader *r, String *key) {
    if (r->index < r->length && r->path[r->index] == '"') {
        key->data = r->buffer;
        if (unescape(r->path, r->length, &r->index, r->buffer, &key->length) != STRING_OK) {
            return STEP_INVALID;
        }
    } else {
        const char *start = r->path + r->index;
        const char *dot = memchr(start, '.', r->length - r->index);
        key->data = start;
        key->length = dot ? (size_t)(dot - start) : r->length - r->index;
        r->index += key->length;
    }
    if (key->length == 0) {
        return STEP_INVALID;
    }
    if (r->index == r->length) {
        return STEP_LAST_KEY;
    }
    return r->path[r->index++] == '.' ? STEP_KEY : STEP_INVALID;
}

/* Whether part of a path can select an item of a list. */
static bool is_index(String text) {
    size_t i = 0;
    return skip_digits(text.data, text.length, &i) && i == text.length
           && (text.data[0] != '0' || text.length == 1);
}

/* Finds what a part of a path refers to inside a value, or NULL. */
static const Value *find_part(const Value *in, String part) {
    if (in->kind == SEALCONF_OBJECT) {
        return find_key(in->as.object, part);
    }
    if (in->kind != SEALCONF_LIST || !is_index(part)) {
        return NULL;
    }
    size_t count = in->as.list.count;
    size_t index = 0;
    for (size_t i = 0; i < part.length; i++) {
        size_t digit = (size_t)(part.data[i] - '0');
        if (index > (SIZE_MAX - digit) / 10) {
            return NULL;
        }
        index = index * 10 + digit;
    }
    return index < count ? &in->as.list.items[index] : NULL;
}

static Value value_of(const sealconf *object) {
    Value value;
    value.kind = SEALCONF_OBJECT;
    value.as.object = object;
    return value;
}

/*
 * Starts a message about the first `count` parts of a path inside an object, and
 * about an item of the list there unless `item` is NULL. Every part before the last
 * must exist.
 */
static Writer path_error(const sealconf *object, PathReader r, size_t count, const size_t *item,
                         sealconf_error *error) {
    Writer w = write_to(error);
    put_text(&w, "`");
    bool dot = put_object_path(&w, object);
    Value root = value_of(object);
    const Value *in = &root;
    r.index = 0;
    for (size_t i = 0; i < count; i++) {
        String part;
        next_key(&r, &part);
        if (dot) {
            put_text(&w, ".");
        }
        if (in && in->kind == SEALCONF_LIST) {
            put(&w, part.data, part.length);
        } else {
            put_key(&w, part);
        }
        in = in ? find_part(in, part) : NULL;
        dot = true;
    }
    if (item) {
        put_text(&w, ".");
        put_number(&w, false, *item);
    }
    put_text(&w, "` ");
    return w;
}

static const char *not_an_object(const Value *value) {
    return value->kind == SEALCONF_LIST ? "is a list, not an object" : "is a value, not an object";
}

/* Finds a value, using a buffer at least as long as the path. */
static const Value *find_with_buffer(const sealconf *config, PathReader *r, size_t *count,
                                     sealconf_error *error) {
    String key;
    Step step;
    *count = 0;
    /* Check the whole path first: an invalid one is always an error. */
    do {
        step = next_key(r, &key);
        ++*count;
    } while (step == STEP_KEY);
    if (step == STEP_INVALID) {
        String path = {r->path, r->length};
        Writer w = write_to(error);
        put_text(&w, "invalid path ");
        put_quoted(&w, path);
        return NULL;
    }

    r->index = 0;
    Value root = value_of(config);
    const Value *in = &root;
    for (size_t i = 1;; i++) {
        next_key(r, &key);
        bool in_list = in->kind == SEALCONF_LIST && is_index(key);
        if (in->kind != SEALCONF_OBJECT && !in_list) {
            Writer w = path_error(config, *r, i - 1, NULL, error);
            put_text(&w, not_an_object(in));
            return NULL;
        }
        const Value *found = find_part(in, key);
        if (!found) {
            Writer w = path_error(config, *r, i, NULL, error);
            put_text(&w, "does not exist");
            if (in_list) {
                put_text(&w, "; the list has ");
                put_number(&w, false, in->as.list.count);
                put_text(&w, in->as.list.count == 1 ? " item" : " items");
            }
            return NULL;
        }
        if (i == *count) {
            return found;
        }
        in = found;
    }
}

/* ---- Reading values ---- */

typedef enum Type {
    TYPE_U8,
    TYPE_U16,
    TYPE_U32,
    TYPE_U64,
    TYPE_I8,
    TYPE_I16,
    TYPE_I32,
    TYPE_I64,
    TYPE_F32,
    TYPE_F64,
    TYPE_BOOL,
    TYPE_STRING
} Type;

static const struct {
    const char *name;
    size_t size;
    /* For integers: the largest value, and the size of the smallest. */
    uint64_t max;
    uint64_t min;
} types[] = {
    [TYPE_U8] = {"u8", sizeof(uint8_t), UINT8_MAX, 0},
    [TYPE_U16] = {"u16", sizeof(uint16_t), UINT16_MAX, 0},
    [TYPE_U32] = {"u32", sizeof(uint32_t), UINT32_MAX, 0},
    [TYPE_U64] = {"u64", sizeof(uint64_t), UINT64_MAX, 0},
    [TYPE_I8] = {"i8", sizeof(int8_t), INT8_MAX, (uint64_t)INT8_MAX + 1},
    [TYPE_I16] = {"i16", sizeof(int16_t), INT16_MAX, (uint64_t)INT16_MAX + 1},
    [TYPE_I32] = {"i32", sizeof(int32_t), INT32_MAX, (uint64_t)INT32_MAX + 1},
    [TYPE_I64] = {"i64", sizeof(int64_t), INT64_MAX, (uint64_t)INT64_MAX + 1},
    [TYPE_F32] = {"f32", sizeof(float), 0, 0},
    [TYPE_F64] = {"f64", sizeof(double), 0, 0},
    [TYPE_BOOL] = {"bool", sizeof(bool), 0, 0},
    [TYPE_STRING] = {"string", sizeof(String), 0, 0},
};

static bool is_float_type(Type type) {
    return type == TYPE_F32 || type == TYPE_F64;
}

static sealconf_kind kind_of(Type type) {
    switch (type) {
        case TYPE_F32:
        case TYPE_F64: return SEALCONF_FLOAT;
        case TYPE_BOOL: return SEALCONF_BOOL;
        case TYPE_STRING: return SEALCONF_STRING;
        default: return SEALCONF_INT;
    }
}

/* Whether a value has the right kind for a type. Integers can become floats. */
static bool matches(const Value *value, Type type) {
    return value->kind == kind_of(type) || (value->kind == SEALCONF_INT && is_float_type(type));
}

static bool fits(const Value *value, Type type) {
    if (!matches(value, type)) {
        return false;
    }
    if (type == TYPE_F32 && value->kind == SEALCONF_FLOAT) {
        float single = value->as.floating.single;
        return single <= FLT_MAX && single >= -FLT_MAX;
    }
    if (kind_of(type) == SEALCONF_INT) {
        uint64_t limit = value->as.integer.negative ? types[type].min : types[type].max;
        return value->as.integer.magnitude <= limit;
    }
    return true;
}

/* Stores a value that fits at `out[index]`. */
static void store(const Value *value, Type type, void *out, size_t index) {
    uint64_t magnitude = value->kind == SEALCONF_INT ? value->as.integer.magnitude : 0;
    bool negative = value->kind == SEALCONF_INT && value->as.integer.negative;
    /* Subtracting one first keeps the smallest i64 from overflowing. */
    int64_t integer = negative ? -(int64_t)(magnitude - 1) - 1 : 0;
    if (!negative && magnitude <= INT64_MAX) {
        integer = (int64_t)magnitude;
    }
    switch (type) {
        case TYPE_U8: ((uint8_t *)out)[index] = (uint8_t)magnitude; break;
        case TYPE_U16: ((uint16_t *)out)[index] = (uint16_t)magnitude; break;
        case TYPE_U32: ((uint32_t *)out)[index] = (uint32_t)magnitude; break;
        case TYPE_U64: ((uint64_t *)out)[index] = magnitude; break;
        case TYPE_I8: ((int8_t *)out)[index] = (int8_t)integer; break;
        case TYPE_I16: ((int16_t *)out)[index] = (int16_t)integer; break;
        case TYPE_I32: ((int32_t *)out)[index] = (int32_t)integer; break;
        case TYPE_I64: ((int64_t *)out)[index] = integer; break;
        case TYPE_F32: {
            float single = (float)magnitude;
            if (value->kind == SEALCONF_FLOAT) {
                single = value->as.floating.single;
            }
            ((float *)out)[index] = negative ? -single : single;
            break;
        }
        case TYPE_F64: {
            double number = (double)magnitude;
            if (value->kind == SEALCONF_FLOAT) {
                number = value->as.floating.number;
            }
            ((double *)out)[index] = negative ? -number : number;
            break;
        }
        case TYPE_BOOL: ((bool *)out)[index] = value->as.boolean; break;
        case TYPE_STRING: ((String *)out)[index] = value->as.text; break;
    }
}

static const char *kind_name(const Value *value) {
    static const char *const kinds[] = {
        [SEALCONF_INT] = "a number", [SEALCONF_FLOAT] = "a float",
        [SEALCONF_BOOL] = "a bool",  [SEALCONF_STRING] = "a string",
        [SEALCONF_LIST] = "a list",  [SEALCONF_OBJECT] = "an object",
    };
    return kinds[value->kind];
}

/* Explains why a value does not fit a type, or a list of that type. */
static void put_misfit(Writer *w, const Value *value, Type type, bool list) {
    if (value->kind == SEALCONF_OBJECT) {
        put_text(w, "is an object, not a value");
        return;
    }
    if (list || !matches(value, type)) {
        put_text(w, "should be ");
        put_text(w, types[type].name);
        put_text(w, list ? "[], but is " : ", but is ");
        put_text(w, kind_name(value));
        return;
    }
    put_text(w, "is ");
    if (value->kind == SEALCONF_INT) {
        put_number(w, value->as.integer.negative, value->as.integer.magnitude);
    } else {
        put(w, value->as.floating.text.data, value->as.floating.text.length);
    }
    put_text(w, ", which does not fit in ");
    put_text(w, types[type].name);
}

/* What a lookup is for. */
typedef struct Request {
    enum { WANT_VALUE, WANT_LIST, WANT_OBJECT, WANT_OBJECT_LIST, WANT_LENGTH, WANT_KIND } want;
    Type type;
    /* An array for one value, or for the pointer to a new list. */
    void *out;
    size_t *count;
    sealconf_kind *kind;
    const sealconf **object;
    const sealconf ***objects;
} Request;

/* Where a found value is, for messages. */
typedef struct Place {
    const sealconf *config;
    const PathReader *path;
    size_t keys;
    sealconf_error *error;
} Place;

static Writer error_here(const Place *place, const size_t *item) {
    return path_error(place->config, *place->path, place->keys, item, place->error);
}

static bool answer_list(const Place *place, const Value *found, const Request *request) {
    const Value *items = found->as.list.items;
    size_t count = found->as.list.count;
    for (size_t i = 0; i < count; i++) {
        if (!fits(&items[i], request->type)) {
            Writer w = error_here(place, &i);
            put_misfit(&w, &items[i], request->type, false);
            return false;
        }
    }
    void *list = NULL;
    if (count > 0) {
        /* Cannot overflow: the items in the config take more space than this. */
        list = malloc(count * types[request->type].size);
        if (!list) {
            return out_of_memory(place->error);
        }
        for (size_t i = 0; i < count; i++) {
            store(&items[i], request->type, list, i);
        }
    }
    memcpy(request->out, &list, sizeof(list));
    *request->count = count;
    return true;
}

static bool answer_object_list(const Place *place, const Value *found, const Request *request) {
    const Value *items = found->as.list.items;
    size_t count = found->as.list.count;
    for (size_t i = 0; i < count; i++) {
        if (items[i].kind != SEALCONF_OBJECT) {
            Writer w = error_here(place, &i);
            put_text(&w, not_an_object(&items[i]));
            return false;
        }
    }
    const sealconf **list = NULL;
    if (count > 0) {
        /* Cannot overflow, as above. */
        list = malloc(count * sizeof(*list));
        if (!list) {
            return out_of_memory(place->error);
        }
        for (size_t i = 0; i < count; i++) {
            list[i] = items[i].as.object;
        }
    }
    *request->objects = list;
    *request->count = count;
    return true;
}

static bool answer(const Place *place, const Value *found, const Request *request) {
    bool is_list = found->kind == SEALCONF_LIST;
    switch (request->want) {
        case WANT_KIND: *request->kind = found->kind; return true;
        case WANT_OBJECT:
            if (found->kind == SEALCONF_OBJECT) {
                *request->object = found->as.object;
                return true;
            }
            break;
        case WANT_OBJECT_LIST:
            if (is_list) {
                return answer_object_list(place, found, request);
            }
            break;
        case WANT_LENGTH:
            if (is_list) {
                *request->count = found->as.list.count;
                return true;
            }
            break;
        case WANT_VALUE:
            if (fits(found, request->type)) {
                store(found, request->type, request->out, 0);
                return true;
            }
            break;
        case WANT_LIST:
            if (is_list) {
                return answer_list(place, found, request);
            }
            break;
    }

    Writer w = error_here(place, NULL);
    switch (request->want) {
        case WANT_KIND: break;
        case WANT_OBJECT: put_text(&w, not_an_object(found)); break;
        case WANT_OBJECT_LIST:
            put_text(&w, "should be a list of objects, but is ");
            put_text(&w, kind_name(found));
            break;
        case WANT_LENGTH:
            put_text(&w, "should be a list, but is ");
            put_text(&w, kind_name(found));
            break;
        case WANT_VALUE: put_misfit(&w, found, request->type, false); break;
        case WANT_LIST: put_misfit(&w, found, request->type, true); break;
    }
    return false;
}

static bool look_up(const sealconf *config, const char *path, const Request *request,
                    sealconf_error *error) {
    char small[256];
    size_t length = strlen(path);
    char *buffer = length <= sizeof(small) ? small : malloc(length);
    if (!buffer) {
        return out_of_memory(error);
    }
    PathReader r = {path, length, 0, buffer};
    size_t keys;
    const Value *found = find_with_buffer(config, &r, &keys, error);
    Place place = {config, &r, keys, error};
    bool ok = found && answer(&place, found, request);
    if (buffer != small) {
        free(buffer);
    }
    return ok;
}

const sealconf *sealconf_get_object(const sealconf *config, const char *path,
                                    sealconf_error *error) {
    const sealconf *object = NULL;
    Request request = {.want = WANT_OBJECT, .object = &object};
    look_up(config, path, &request, error);
    return object;
}

bool sealconf_get_object_list(const sealconf *config, const char *path, const sealconf ***out,
                              size_t *count, sealconf_error *error) {
    Request request = {.want = WANT_OBJECT_LIST, .count = count, .objects = out};
    return look_up(config, path, &request, error);
}

bool sealconf_get_length(const sealconf *config, const char *path, size_t *out,
                         sealconf_error *error) {
    Request request = {.want = WANT_LENGTH, .count = out};
    return look_up(config, path, &request, error);
}

bool sealconf_get_kind(const sealconf *config, const char *path, sealconf_kind *out,
                       sealconf_error *error) {
    Request request = {.want = WANT_KIND, .kind = out};
    return look_up(config, path, &request, error);
}

bool sealconf_contains(const sealconf *config, const char *path) {
    sealconf_kind kind;
    return sealconf_get_kind(config, path, &kind, NULL);
}

size_t sealconf_key_count(const sealconf *config) {
    return config->count;
}

sealconf_string sealconf_key(const sealconf *config, size_t index) {
    return config->entries[index].key;
}

#define GETTERS(name, ctype, item_type)                                                            \
    bool sealconf_get_##name(const sealconf *config, const char *path, ctype *out,                 \
                             sealconf_error *error) {                                              \
        Request request = {.want = WANT_VALUE, .type = item_type, .out = out};                     \
        return look_up(config, path, &request, error);                                             \
    }                                                                                              \
    bool sealconf_get_##name##_list(const sealconf *config, const char *path, ctype **out,         \
                                    size_t *count, sealconf_error *error) {                        \
        Request request = {.want = WANT_LIST, .type = item_type, .out = out, .count = count};      \
        return look_up(config, path, &request, error);                                             \
    }

GETTERS(u8, uint8_t, TYPE_U8)
GETTERS(u16, uint16_t, TYPE_U16)
GETTERS(u32, uint32_t, TYPE_U32)
GETTERS(u64, uint64_t, TYPE_U64)
GETTERS(i8, int8_t, TYPE_I8)
GETTERS(i16, int16_t, TYPE_I16)
GETTERS(i32, int32_t, TYPE_I32)
GETTERS(i64, int64_t, TYPE_I64)
GETTERS(f32, float, TYPE_F32)
GETTERS(f64, double, TYPE_F64)
GETTERS(bool, bool, TYPE_BOOL)
GETTERS(string, sealconf_string, TYPE_STRING)

char *sealconf_quote_key(const char *key) {
    String text = {key, strlen(key)};
    if (text.length > (SIZE_MAX - 3) / 2) {
        return NULL;
    }
    /* Every character may need a backslash, plus two quotes and a zero byte. */
    size_t capacity = text.length * 2 + 2;
    char *out = malloc(capacity + 1);
    if (!out) {
        return NULL;
    }
    Writer w = {out, 0, capacity};
    out[0] = '\0';
    put_key(&w, text);
    return out;
}
