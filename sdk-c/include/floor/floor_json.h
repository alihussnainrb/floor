/*
 * A small JSON reader and writer, without allocation, for Floor's messages and your own.
 *
 * Reading: floor_json_find looks a key up in an object and gives back where its value is in
 * the text, so you can look inside it again (command args, config settings).
 *
 *     floor_json_value_t v;
 *     int64_t sw;
 *     if (floor_json_find(cmd->args, cmd->args_len, "switch", &v) == 1 &&
 *         floor_json_int(&v, &sw) == 0) { ... }
 *
 * Writing: floor_jw_t fills a buffer with an object.
 *
 *     char buf[128];
 *     floor_jw_t w;
 *     floor_jw_init(&w, buf, sizeof buf);
 *     floor_jw_double(&w, "temp_c", 21.5);
 *     floor_jw_int(&w, "lamps_on", 4);
 *     if (floor_jw_finish(&w) < 0) { ... too big ... }
 *     floor_publish_telemetry(&dev, buf);
 */
#ifndef FLOOR_JSON_H
#define FLOOR_JSON_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef enum {
    FLOOR_JSON_NONE = 0,
    FLOOR_JSON_STRING,
    FLOOR_JSON_NUMBER,
    FLOOR_JSON_BOOL,
    FLOOR_JSON_NULL,
    FLOOR_JSON_OBJECT,
    FLOOR_JSON_ARRAY
} floor_json_type_t;

/* A value inside some JSON text. For a string, `start` and `len` cover what's between the
 * quotes, still escaped; for everything else, the whole value. */
typedef struct floor_json_value {
    floor_json_type_t type;
    const char *start;
    size_t len;
} floor_json_value_t;

/* Find `key` in the object `json` (only its own keys, not nested ones). Returns 1 when found,
 * 0 when not, -1 when the text isn't a JSON object. */
int floor_json_find(const char *json, size_t len, const char *key, floor_json_value_t *out);

/* Read a value. Each returns 0, or -1 when it's another type (or doesn't fit). */
int floor_json_string(const floor_json_value_t *v, char *out, size_t cap); /* unescaped, NUL-terminated */
int floor_json_int(const floor_json_value_t *v, int64_t *out);
int floor_json_double(const floor_json_value_t *v, double *out);
int floor_json_bool(const floor_json_value_t *v, int *out);

/* Skip one value at `p` (whitespace first). Returns where it ends, or NULL if malformed. */
const char *floor_json_skip(const char *p, const char *end, floor_json_value_t *out);

#define FLOOR_JW_DEPTH 8

typedef struct floor_jw {
    char *buf;
    size_t cap;
    size_t len;
    int err;
    int depth;
    uint8_t first[FLOOR_JW_DEPTH];
} floor_jw_t;

/* Start an object in `buf`. */
void floor_jw_init(floor_jw_t *w, char *buf, size_t cap);
void floor_jw_str(floor_jw_t *w, const char *key, const char *value); /* NULL writes null */
void floor_jw_strn(floor_jw_t *w, const char *key, const char *value, size_t len);
void floor_jw_int(floor_jw_t *w, const char *key, int64_t value);
void floor_jw_double(floor_jw_t *w, const char *key, double value); /* NaN and inf write null */
void floor_jw_bool(floor_jw_t *w, const char *key, int value);
void floor_jw_null(floor_jw_t *w, const char *key);
/* A value that is already JSON, copied as it is. */
void floor_jw_raw(floor_jw_t *w, const char *key, const char *json, size_t len);
/* A nested object: floor_jw_object(w, "gps"); ...; floor_jw_end(w); */
void floor_jw_object(floor_jw_t *w, const char *key);
void floor_jw_end(floor_jw_t *w);
/* Close the object. Returns its length, or FLOOR_ERR_TOO_BIG (-2) when it didn't fit. */
int floor_jw_finish(floor_jw_t *w);

#ifdef __cplusplus
}
#endif

#endif /* FLOOR_JSON_H */
