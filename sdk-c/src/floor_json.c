#include "floor/floor_json.h"

#include <math.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

/* ---- Reading ------------------------------------------------------------------------------ */

static const char *ws(const char *p, const char *end)
{
    while (p < end && (*p == ' ' || *p == '\t' || *p == '\n' || *p == '\r'))
        p++;
    return p;
}

/* After the opening quote; returns the closing quote. */
static const char *string_end(const char *p, const char *end)
{
    while (p < end) {
        if (*p == '\\') {
            p += 2;
            continue;
        }
        if (*p == '"')
            return p;
        if ((unsigned char)*p < 0x20)
            return NULL;
        p++;
    }
    return NULL;
}

static const char *skip_depth(const char *p, const char *end, floor_json_value_t *out, int depth);

static const char *skip_container(const char *p, const char *end, char close, int depth)
{
    /* p is just after '{' or '['. */
    p = ws(p, end);
    if (p < end && *p == close)
        return p + 1;
    for (;;) {
        floor_json_value_t v;
        if (close == '}') {
            p = ws(p, end);
            if (p >= end || *p != '"')
                return NULL;
            p = string_end(p + 1, end);
            if (!p)
                return NULL;
            p = ws(p + 1, end);
            if (p >= end || *p != ':')
                return NULL;
            p++;
        }
        p = skip_depth(p, end, &v, depth + 1);
        if (!p)
            return NULL;
        p = ws(p, end);
        if (p >= end)
            return NULL;
        if (*p == ',') {
            p++;
            continue;
        }
        if (*p == close)
            return p + 1;
        return NULL;
    }
}

static const char *skip_depth(const char *p, const char *end, floor_json_value_t *out, int depth)
{
    const char *start;
    if (depth > 32)
        return NULL;
    p = ws(p, end);
    if (p >= end)
        return NULL;
    start = p;
    switch (*p) {
    case '"': {
        const char *q = string_end(p + 1, end);
        if (!q)
            return NULL;
        out->type = FLOOR_JSON_STRING;
        out->start = p + 1;
        out->len = (size_t)(q - p - 1);
        return q + 1;
    }
    case '{':
    case '[': {
        const char *q = skip_container(p + 1, end, *p == '{' ? '}' : ']', depth);
        if (!q)
            return NULL;
        out->type = *p == '{' ? FLOOR_JSON_OBJECT : FLOOR_JSON_ARRAY;
        out->start = start;
        out->len = (size_t)(q - start);
        return q;
    }
    case 't':
        if (end - p >= 4 && memcmp(p, "true", 4) == 0) {
            out->type = FLOOR_JSON_BOOL;
            out->start = p;
            out->len = 4;
            return p + 4;
        }
        return NULL;
    case 'f':
        if (end - p >= 5 && memcmp(p, "false", 5) == 0) {
            out->type = FLOOR_JSON_BOOL;
            out->start = p;
            out->len = 5;
            return p + 5;
        }
        return NULL;
    case 'n':
        if (end - p >= 4 && memcmp(p, "null", 4) == 0) {
            out->type = FLOOR_JSON_NULL;
            out->start = p;
            out->len = 4;
            return p + 4;
        }
        return NULL;
    default:
        if (*p == '-' || (*p >= '0' && *p <= '9')) {
            while (p < end && (*p == '-' || *p == '+' || *p == '.' || *p == 'e' || *p == 'E' ||
                               (*p >= '0' && *p <= '9')))
                p++;
            out->type = FLOOR_JSON_NUMBER;
            out->start = start;
            out->len = (size_t)(p - start);
            return p;
        }
        return NULL;
    }
}

const char *floor_json_skip(const char *p, const char *end, floor_json_value_t *out)
{
    floor_json_value_t tmp;
    return skip_depth(p, end, out ? out : &tmp, 0);
}

static int key_equals(const char *k, size_t klen, const char *want)
{
    /* Keys Floor sends have no escapes; compare escaped text directly. */
    size_t n = strlen(want);
    return n == klen && memcmp(k, want, n) == 0;
}

int floor_json_find(const char *json, size_t len, const char *key, floor_json_value_t *out)
{
    const char *end = json + len;
    const char *p = ws(json, end);
    if (p >= end || *p != '{')
        return -1;
    p = ws(p + 1, end);
    if (p < end && *p == '}')
        return 0;
    for (;;) {
        const char *k, *kend;
        floor_json_value_t v;
        p = ws(p, end);
        if (p >= end || *p != '"')
            return -1;
        k = p + 1;
        kend = string_end(k, end);
        if (!kend)
            return -1;
        p = ws(kend + 1, end);
        if (p >= end || *p != ':')
            return -1;
        p = floor_json_skip(p + 1, end, &v);
        if (!p)
            return -1;
        if (key_equals(k, (size_t)(kend - k), key)) {
            if (out)
                *out = v;
            return 1;
        }
        p = ws(p, end);
        if (p >= end)
            return -1;
        if (*p == ',') {
            p++;
            continue;
        }
        if (*p == '}')
            return 0;
        return -1;
    }
}

static int hex4(const char *p, unsigned *out)
{
    unsigned v = 0;
    int i;
    for (i = 0; i < 4; i++) {
        char c = p[i];
        v <<= 4;
        if (c >= '0' && c <= '9')
            v |= (unsigned)(c - '0');
        else if (c >= 'a' && c <= 'f')
            v |= (unsigned)(c - 'a' + 10);
        else if (c >= 'A' && c <= 'F')
            v |= (unsigned)(c - 'A' + 10);
        else
            return -1;
    }
    *out = v;
    return 0;
}

int floor_json_string(const floor_json_value_t *v, char *out, size_t cap)
{
    const char *p, *end;
    size_t n = 0;
    if (!v || v->type != FLOOR_JSON_STRING || cap == 0)
        return -1;
    p = v->start;
    end = v->start + v->len;
#define PUT(c)                    \
    do {                          \
        if (n + 1 >= cap)         \
            return -1;            \
        out[n++] = (char)(c);     \
    } while (0)
    while (p < end) {
        char c = *p++;
        if (c != '\\') {
            PUT(c);
            continue;
        }
        if (p >= end)
            return -1;
        c = *p++;
        switch (c) {
        case '"': PUT('"'); break;
        case '\\': PUT('\\'); break;
        case '/': PUT('/'); break;
        case 'b': PUT('\b'); break;
        case 'f': PUT('\f'); break;
        case 'n': PUT('\n'); break;
        case 'r': PUT('\r'); break;
        case 't': PUT('\t'); break;
        case 'u': {
            unsigned cp, lo;
            if (end - p < 4 || hex4(p, &cp) != 0)
                return -1;
            p += 4;
            if (cp >= 0xD800 && cp <= 0xDBFF) {
                if (end - p < 6 || p[0] != '\\' || p[1] != 'u' || hex4(p + 2, &lo) != 0 ||
                    lo < 0xDC00 || lo > 0xDFFF)
                    return -1;
                p += 6;
                cp = 0x10000 + ((cp - 0xD800) << 10) + (lo - 0xDC00);
            }
            if (cp < 0x80) {
                PUT(cp);
            } else if (cp < 0x800) {
                PUT(0xC0 | (cp >> 6));
                PUT(0x80 | (cp & 0x3F));
            } else if (cp < 0x10000) {
                PUT(0xE0 | (cp >> 12));
                PUT(0x80 | ((cp >> 6) & 0x3F));
                PUT(0x80 | (cp & 0x3F));
            } else {
                PUT(0xF0 | (cp >> 18));
                PUT(0x80 | ((cp >> 12) & 0x3F));
                PUT(0x80 | ((cp >> 6) & 0x3F));
                PUT(0x80 | (cp & 0x3F));
            }
            break;
        }
        default:
            return -1;
        }
    }
#undef PUT
    out[n] = '\0';
    return 0;
}

int floor_json_int(const floor_json_value_t *v, int64_t *out)
{
    char tmp[32];
    char *e;
    long long x;
    if (!v || v->type != FLOOR_JSON_NUMBER || v->len >= sizeof tmp)
        return -1;
    memcpy(tmp, v->start, v->len);
    tmp[v->len] = '\0';
    x = strtoll(tmp, &e, 10);
    if (*e != '\0') {
        /* 1.0 or 1e3: read as a double if it's whole. */
        double d = strtod(tmp, &e);
        if (*e != '\0' || d > 9.2e18 || d < -9.2e18 || (double)(long long)d != d)
            return -1;
        x = (long long)d;
    }
    *out = (int64_t)x;
    return 0;
}

int floor_json_double(const floor_json_value_t *v, double *out)
{
    char tmp[40];
    char *e;
    if (!v || v->type != FLOOR_JSON_NUMBER || v->len >= sizeof tmp)
        return -1;
    memcpy(tmp, v->start, v->len);
    tmp[v->len] = '\0';
    *out = strtod(tmp, &e);
    return *e == '\0' ? 0 : -1;
}

int floor_json_bool(const floor_json_value_t *v, int *out)
{
    if (!v || v->type != FLOOR_JSON_BOOL)
        return -1;
    *out = v->len == 4;
    return 0;
}

/* ---- Writing ------------------------------------------------------------------------------ */

static void put(floor_jw_t *w, const char *s, size_t n)
{
    if (w->err)
        return;
    /* Keep a byte for the closing brace's NUL. */
    if (w->len + n + 1 > w->cap) {
        w->err = 1;
        return;
    }
    memcpy(w->buf + w->len, s, n);
    w->len += n;
    w->buf[w->len] = '\0';
}

static void putc_(floor_jw_t *w, char c)
{
    put(w, &c, 1);
}

static void put_escaped(floor_jw_t *w, const char *s, size_t n)
{
    static const char hex[] = "0123456789abcdef";
    size_t i, run = 0;
    putc_(w, '"');
    for (i = 0; i < n; i++) {
        unsigned char c = (unsigned char)s[i];
        const char *esc = NULL;
        char u[6];
        if (c == '"')
            esc = "\\\"";
        else if (c == '\\')
            esc = "\\\\";
        else if (c == '\n')
            esc = "\\n";
        else if (c == '\r')
            esc = "\\r";
        else if (c == '\t')
            esc = "\\t";
        else if (c < 0x20) {
            u[0] = '\\';
            u[1] = 'u';
            u[2] = '0';
            u[3] = '0';
            u[4] = hex[c >> 4];
            u[5] = hex[c & 15];
        }
        if (esc || c < 0x20) {
            put(w, s + run, i - run);
            if (esc)
                put(w, esc, strlen(esc));
            else
                put(w, u, 6);
            run = i + 1;
        }
    }
    put(w, s + run, n - run);
    putc_(w, '"');
}

static void key_(floor_jw_t *w, const char *key)
{
    if (!w->first[w->depth])
        putc_(w, ',');
    w->first[w->depth] = 0;
    put_escaped(w, key, strlen(key));
    putc_(w, ':');
}

void floor_jw_init(floor_jw_t *w, char *buf, size_t cap)
{
    w->buf = buf;
    w->cap = cap;
    w->len = 0;
    w->err = 0;
    w->depth = 0;
    w->first[0] = 1;
    if (cap)
        buf[0] = '\0';
    putc_(w, '{');
}

void floor_jw_strn(floor_jw_t *w, const char *key, const char *value, size_t len)
{
    key_(w, key);
    if (value)
        put_escaped(w, value, len);
    else
        put(w, "null", 4);
}

void floor_jw_str(floor_jw_t *w, const char *key, const char *value)
{
    floor_jw_strn(w, key, value, value ? strlen(value) : 0);
}

void floor_jw_int(floor_jw_t *w, const char *key, int64_t value)
{
    char tmp[24];
    int n = snprintf(tmp, sizeof tmp, "%lld", (long long)value);
    key_(w, key);
    put(w, tmp, (size_t)n);
}

void floor_jw_double(floor_jw_t *w, const char *key, double value)
{
    char tmp[32];
    int n;
    key_(w, key);
    if (isnan(value) || isinf(value)) {
        put(w, "null", 4);
        return;
    }
    n = snprintf(tmp, sizeof tmp, "%.15g", value);
    put(w, tmp, (size_t)n);
}

void floor_jw_bool(floor_jw_t *w, const char *key, int value)
{
    key_(w, key);
    if (value)
        put(w, "true", 4);
    else
        put(w, "false", 5);
}

void floor_jw_null(floor_jw_t *w, const char *key)
{
    key_(w, key);
    put(w, "null", 4);
}

void floor_jw_raw(floor_jw_t *w, const char *key, const char *json, size_t len)
{
    key_(w, key);
    if (json && len)
        put(w, json, len);
    else
        put(w, "null", 4);
}

void floor_jw_object(floor_jw_t *w, const char *key)
{
    key_(w, key);
    if (w->depth + 1 >= FLOOR_JW_DEPTH) {
        w->err = 1;
        return;
    }
    putc_(w, '{');
    w->depth++;
    w->first[w->depth] = 1;
}

void floor_jw_end(floor_jw_t *w)
{
    if (w->depth == 0) {
        w->err = 1;
        return;
    }
    putc_(w, '}');
    w->depth--;
}

int floor_jw_finish(floor_jw_t *w)
{
    while (w->depth > 0)
        floor_jw_end(w);
    putc_(w, '}');
    if (w->err) {
        if (w->cap)
            w->buf[0] = '\0';
        return -2;
    }
    return (int)w->len;
}
