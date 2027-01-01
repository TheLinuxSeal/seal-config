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

/*
 * Reads compiled Seal Config files (.slcfc). Needs C99 or C++, and no libraries.
 *
 *     sealconf_error error;
 *     sealconf *config = sealconf_load("game.slcfc", &error);
 *     uint8_t distance;
 *     if (!config
 *         || !sealconf_get_u8(config, "profiles.small.render_distance", &distance, &error)) {
 *         fprintf(stderr, "%s\n", error.message);
 *     }
 *     sealconf_free(config);
 *
 * Paths separate keys with dots. A key that contains a dot or starts with a quote
 * must be quoted, as in profiles."v1.0".name; sealconf_quote_key does this. A
 * number selects an item of a list, counted from 0, as in addresses.0.port.
 *
 * Every `error` parameter may be NULL. A function that fails does not change its
 * output parameters. A loaded config never changes, so threads can share it.
 */
#ifndef SEALCONF_H
#define SEALCONF_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/* The version of the compiled format that this reader understands. */
#define SEALCONF_FORMAT_VERSION 1

/* A compiled config, or one of the objects inside it. */
typedef struct sealconf sealconf;

/* Why a function failed. Very long messages are cut short. */
typedef struct sealconf_error {
    char message[512];
} sealconf_error;

/*
 * UTF-8 text that belongs to a config and lives as long as it does. There is
 * always a zero byte after the end, but the text can also contain zero bytes.
 */
typedef struct sealconf_string {
    const char *data;
    size_t length;
} sealconf_string;

/* What a value is. An integer can also be read as a float. */
typedef enum sealconf_kind {
    SEALCONF_INT,
    SEALCONF_FLOAT,
    SEALCONF_BOOL,
    SEALCONF_STRING,
    SEALCONF_LIST,
    SEALCONF_OBJECT
} sealconf_kind;

/* Loading. These return NULL on failure. Free the result with sealconf_free. */

sealconf *sealconf_load(const char *file, sealconf_error *error);
sealconf *sealconf_parse(const char *text, size_t length, sealconf_error *error);

/*
 * Frees a loaded config, with every object and string inside it. Only for
 * configs from sealconf_load and sealconf_parse, or NULL.
 */
void sealconf_free(sealconf *config);

/* Structure */

/* Finds an object inside another. It belongs to the config: do not free it. */
const sealconf *sealconf_get_object(const sealconf *config, const char *path,
                                    sealconf_error *error);

/*
 * Finds every object in a list of objects. On success, `*out` is a new array that
 * you must release with free(). It is NULL if the list is empty. The objects belong
 * to the config: do not free them.
 */
bool sealconf_get_object_list(const sealconf *config, const char *path, const sealconf ***out,
                              size_t *count, sealconf_error *error);

/* The number of items in a list of any kind. */
bool sealconf_get_length(const sealconf *config, const char *path, size_t *out,
                         sealconf_error *error);

/* What is at a path, for fields whose type the application does not know. */
bool sealconf_get_kind(const sealconf *config, const char *path, sealconf_kind *out,
                       sealconf_error *error);

/* Whether there is a value or an object at a path. */
bool sealconf_contains(const sealconf *config, const char *path);

/*
 * The names directly inside an object, in the order of the file. `index` must be
 * less than the count.
 */
size_t sealconf_key_count(const sealconf *config);
sealconf_string sealconf_key(const sealconf *config, size_t index);

/* Single values. These return false if the value is missing or does not fit. */

bool sealconf_get_u8(const sealconf *config, const char *path, uint8_t *out, sealconf_error *error);
bool sealconf_get_u16(const sealconf *config, const char *path, uint16_t *out,
                      sealconf_error *error);
bool sealconf_get_u32(const sealconf *config, const char *path, uint32_t *out,
                      sealconf_error *error);
bool sealconf_get_u64(const sealconf *config, const char *path, uint64_t *out,
                      sealconf_error *error);
bool sealconf_get_i8(const sealconf *config, const char *path, int8_t *out, sealconf_error *error);
bool sealconf_get_i16(const sealconf *config, const char *path, int16_t *out,
                      sealconf_error *error);
bool sealconf_get_i32(const sealconf *config, const char *path, int32_t *out,
                      sealconf_error *error);
bool sealconf_get_i64(const sealconf *config, const char *path, int64_t *out,
                      sealconf_error *error);
bool sealconf_get_f32(const sealconf *config, const char *path, float *out, sealconf_error *error);
bool sealconf_get_f64(const sealconf *config, const char *path, double *out, sealconf_error *error);
bool sealconf_get_bool(const sealconf *config, const char *path, bool *out, sealconf_error *error);
bool sealconf_get_string(const sealconf *config, const char *path, sealconf_string *out,
                         sealconf_error *error);

/*
 * Lists. On success, `*out` is a new array that you must release with free(). It
 * is NULL if the list is empty. The strings in a string list belong to the config.
 */

bool sealconf_get_u8_list(const sealconf *config, const char *path, uint8_t **out, size_t *count,
                          sealconf_error *error);
bool sealconf_get_u16_list(const sealconf *config, const char *path, uint16_t **out, size_t *count,
                           sealconf_error *error);
bool sealconf_get_u32_list(const sealconf *config, const char *path, uint32_t **out, size_t *count,
                           sealconf_error *error);
bool sealconf_get_u64_list(const sealconf *config, const char *path, uint64_t **out, size_t *count,
                           sealconf_error *error);
bool sealconf_get_i8_list(const sealconf *config, const char *path, int8_t **out, size_t *count,
                          sealconf_error *error);
bool sealconf_get_i16_list(const sealconf *config, const char *path, int16_t **out, size_t *count,
                           sealconf_error *error);
bool sealconf_get_i32_list(const sealconf *config, const char *path, int32_t **out, size_t *count,
                           sealconf_error *error);
bool sealconf_get_i64_list(const sealconf *config, const char *path, int64_t **out, size_t *count,
                           sealconf_error *error);
bool sealconf_get_f32_list(const sealconf *config, const char *path, float **out, size_t *count,
                           sealconf_error *error);
bool sealconf_get_f64_list(const sealconf *config, const char *path, double **out, size_t *count,
                           sealconf_error *error);
bool sealconf_get_bool_list(const sealconf *config, const char *path, bool **out, size_t *count,
                            sealconf_error *error);
bool sealconf_get_string_list(const sealconf *config, const char *path, sealconf_string **out,
                              size_t *count, sealconf_error *error);

/* Helpers */

/*
 * Writes a key so that it can be used in a path. Release the result with free().
 * Returns NULL if memory runs out. A path cannot contain zero bytes, so neither
 * can the key.
 */
char *sealconf_quote_key(const char *key);

/*
 * Copies the source hash from a compiled file's header, without reading the rest:
 * SHA-256(SHA-256(template) || SHA-256(config)), in hexadecimal.
 */
bool sealconf_source_hash(const char *text, size_t length, char out[65], sealconf_error *error);

#ifdef __cplusplus
}
#endif

#endif
