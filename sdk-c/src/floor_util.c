#include "floor/floor.h"

#include <string.h>

/* ---- SHA-256 (FIPS 180-4) ----------------------------------------------------------------- */

static const uint32_t K[64] = {
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2};

#define ROR(x, n) (((x) >> (n)) | ((x) << (32 - (n))))

static void sha256_block(floor_sha256_t *s, const uint8_t *b)
{
    uint32_t w[64], a, bb, c, d, e, f, g, h;
    int i;
    for (i = 0; i < 16; i++)
        w[i] = (uint32_t)b[4 * i] << 24 | (uint32_t)b[4 * i + 1] << 16 |
               (uint32_t)b[4 * i + 2] << 8 | (uint32_t)b[4 * i + 3];
    for (i = 16; i < 64; i++) {
        uint32_t s0 = ROR(w[i - 15], 7) ^ ROR(w[i - 15], 18) ^ (w[i - 15] >> 3);
        uint32_t s1 = ROR(w[i - 2], 17) ^ ROR(w[i - 2], 19) ^ (w[i - 2] >> 10);
        w[i] = w[i - 16] + s0 + w[i - 7] + s1;
    }
    a = s->h[0];
    bb = s->h[1];
    c = s->h[2];
    d = s->h[3];
    e = s->h[4];
    f = s->h[5];
    g = s->h[6];
    h = s->h[7];
    for (i = 0; i < 64; i++) {
        uint32_t t1 = h + (ROR(e, 6) ^ ROR(e, 11) ^ ROR(e, 25)) + ((e & f) ^ (~e & g)) + K[i] + w[i];
        uint32_t t2 = (ROR(a, 2) ^ ROR(a, 13) ^ ROR(a, 22)) + ((a & bb) ^ (a & c) ^ (bb & c));
        h = g;
        g = f;
        f = e;
        e = d + t1;
        d = c;
        c = bb;
        bb = a;
        a = t1 + t2;
    }
    s->h[0] += a;
    s->h[1] += bb;
    s->h[2] += c;
    s->h[3] += d;
    s->h[4] += e;
    s->h[5] += f;
    s->h[6] += g;
    s->h[7] += h;
}

void floor_sha256_init(floor_sha256_t *s)
{
    static const uint32_t H0[8] = {0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a,
                                   0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19};
    memcpy(s->h, H0, sizeof H0);
    s->len = 0;
    s->fill = 0;
}

void floor_sha256_update(floor_sha256_t *s, const void *data, size_t len)
{
    const uint8_t *p = (const uint8_t *)data;
    s->len += len;
    while (len) {
        size_t n = 64 - s->fill;
        if (n > len)
            n = len;
        memcpy(s->block + s->fill, p, n);
        s->fill += n;
        p += n;
        len -= n;
        if (s->fill == 64) {
            sha256_block(s, s->block);
            s->fill = 0;
        }
    }
}

void floor_sha256_final(floor_sha256_t *s, uint8_t out[32])
{
    uint64_t bits = s->len * 8;
    int i;
    s->block[s->fill++] = 0x80;
    if (s->fill > 56) {
        memset(s->block + s->fill, 0, 64 - s->fill);
        sha256_block(s, s->block);
        s->fill = 0;
    }
    memset(s->block + s->fill, 0, 56 - s->fill);
    for (i = 0; i < 8; i++)
        s->block[56 + i] = (uint8_t)(bits >> (56 - 8 * i));
    sha256_block(s, s->block);
    for (i = 0; i < 8; i++) {
        out[4 * i] = (uint8_t)(s->h[i] >> 24);
        out[4 * i + 1] = (uint8_t)(s->h[i] >> 16);
        out[4 * i + 2] = (uint8_t)(s->h[i] >> 8);
        out[4 * i + 3] = (uint8_t)s->h[i];
    }
}

/* ---- Base64url ---------------------------------------------------------------------------- */

int floor_base64url(const uint8_t *in, size_t len, char *out, size_t cap)
{
    static const char A[] = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    size_t need = (len / 3) * 4 + (len % 3 ? len % 3 + 1 : 0);
    size_t i, n = 0;
    if (need + 1 > cap)
        return -1;
    for (i = 0; i + 2 < len; i += 3) {
        uint32_t v = (uint32_t)in[i] << 16 | (uint32_t)in[i + 1] << 8 | in[i + 2];
        out[n++] = A[v >> 18];
        out[n++] = A[(v >> 12) & 63];
        out[n++] = A[(v >> 6) & 63];
        out[n++] = A[v & 63];
    }
    if (len - i == 1) {
        uint32_t v = (uint32_t)in[i] << 16;
        out[n++] = A[v >> 18];
        out[n++] = A[(v >> 12) & 63];
    } else if (len - i == 2) {
        uint32_t v = (uint32_t)in[i] << 16 | (uint32_t)in[i + 1] << 8;
        out[n++] = A[v >> 18];
        out[n++] = A[(v >> 12) & 63];
        out[n++] = A[(v >> 6) & 63];
    }
    out[n] = '\0';
    return (int)n;
}

/* ---- DER signature ------------------------------------------------------------------------ */

static int der_int(const uint8_t **p, const uint8_t *end, uint8_t out[32])
{
    size_t n;
    const uint8_t *q = *p;
    if (end - q < 2 || q[0] != 0x02)
        return -1;
    n = q[1];
    q += 2;
    if (n == 0 || n > 33 || (size_t)(end - q) < n)
        return -1;
    /* Drop the sign byte (and any other leading zeros). */
    while (n > 32 && *q == 0) {
        q++;
        n--;
    }
    if (n > 32)
        return -1;
    memset(out, 0, 32 - n);
    memcpy(out + 32 - n, q, n);
    *p = q + n;
    return 0;
}

int floor_der_to_raw(const uint8_t *der, size_t len, uint8_t rs[64])
{
    const uint8_t *p = der, *end = der + len;
    if (len < 8 || p[0] != 0x30)
        return FLOOR_ERR_CRYPTO;
    if (p[1] & 0x80) {
        if (p[1] != 0x81 || len < 3)
            return FLOOR_ERR_CRYPTO;
        p += 3;
    } else {
        p += 2;
    }
    if (der_int(&p, end, rs) != 0 || der_int(&p, end, rs + 32) != 0)
        return FLOOR_ERR_CRYPTO;
    return FLOOR_OK;
}

/* ---- Hardware IDs ------------------------------------------------------------------------- */

static int alnum(char c)
{
    return (c >= 'a' && c <= 'z') || (c >= 'A' && c <= 'Z') || (c >= '0' && c <= '9');
}

int floor_valid_hardware_id(const char *id)
{
    size_t i, n;
    if (!id)
        return 0;
    n = strlen(id);
    if (n < 1 || n > 64 || !alnum(id[0]))
        return 0;
    for (i = 0; i < n; i++)
        if (!alnum(id[i]) && id[i] != '.' && id[i] != '_' && id[i] != '-')
            return 0;
    return 1;
}

static int digits(const char *s, size_t n, int *out)
{
    int v = 0;
    size_t i;
    for (i = 0; i < n; i++) {
        if (s[i] < '0' || s[i] > '9')
            return -1;
        v = v * 10 + (s[i] - '0');
    }
    *out = v;
    return 0;
}

int floor_parse_time(const char *s, int64_t *ms)
{
    int y, mo, d, h, mi, se, frac = 0, scale = 100, ahead = 0;
    int64_t era, yoe, doy, doe;
    /* Each check stops at the string's end, so nothing past it is read. */
    if (!s || digits(s, 4, &y) || s[4] != '-' || digits(s + 5, 2, &mo) || s[7] != '-' ||
        digits(s + 8, 2, &d) || (s[10] != 'T' && s[10] != 't' && s[10] != ' ') ||
        digits(s + 11, 2, &h) || s[13] != ':' || digits(s + 14, 2, &mi) || s[16] != ':' ||
        digits(s + 17, 2, &se))
        return -1;
    if (mo < 1 || mo > 12 || d < 1 || d > 31 || h > 23 || mi > 59 || se > 60)
        return -1;
    s += 19;
    if (*s == '.') {
        for (s++; *s >= '0' && *s <= '9'; s++) {
            frac += (*s - '0') * scale;
            scale /= 10;
        }
    }
    if (*s == '+' || *s == '-') {
        int oh, om, sign = *s == '-' ? -1 : 1;
        if (digits(s + 1, 2, &oh) || s[3] != ':' || digits(s + 4, 2, &om) || s[6])
            return -1;
        ahead = sign * (oh * 60 + om);
    } else if ((*s != 'Z' && *s != 'z') || s[1]) {
        return -1;
    }
    /* Days from civil (Howard Hinnant). */
    if (mo <= 2)
        y--;
    era = y / 400;
    yoe = y - era * 400;
    doy = (153 * ((mo + 9) % 12) + 2) / 5 + d - 1;
    doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    *ms = ((era * 146097 + doe - 719468) * 86400 + h * 3600 + (int64_t)(mi - ahead) * 60 + se) *
              1000 +
          frac;
    return 0;
}

static int lower(int c)
{
    return c >= 'A' && c <= 'Z' ? c + 32 : c;
}

/* The scheme as "is it TLS", and where the host and port sit. Returns 0 on success. */
static int split_url(const char *u, int *tls, const char **host, size_t *host_len, int *port)
{
    static const struct {
        const char *name;
        int tls;
    } schemes[] = {{"https://", 1}, {"http://", 0}, {"wss://", 1}, {"ws://", 0}};
    const char *end, *p, *colon = NULL;
    size_t i, k;
    for (i = 0; i < sizeof schemes / sizeof schemes[0]; i++) {
        const char *n = schemes[i].name;
        for (k = 0; n[k] && lower((unsigned char)u[k]) == n[k]; k++)
            ;
        if (!n[k])
            break;
    }
    if (i == sizeof schemes / sizeof schemes[0])
        return -1;
    *tls = schemes[i].tls;
    u += k;
    for (end = u; *end && *end != '/' && *end != '?' && *end != '#' && *end != '\\'; end++) {
        /* "https://floor@elsewhere": nobody writes that in good faith. */
        if (*end == '@')
            return -1;
    }
    for (p = u; p < end; p++) {
        if (*p == ':')
            colon = p;
        else if (*p == ']')
            colon = NULL;
    }
    *host = u;
    *host_len = (size_t)((colon ? colon : end) - u);
    *port = *tls ? 443 : 80;
    if (colon && colon + 1 < end) {
        if (end - colon > 6 || digits(colon + 1, (size_t)(end - colon - 1), port))
            return -1;
    }
    return *host_len ? 0 : -1;
}

int floor_same_origin(const char *a, const char *b)
{
    int ta, tb, pa, pb;
    const char *ha, *hb;
    size_t la, lb, i;
    if (!a || !b || split_url(a, &ta, &ha, &la, &pa) || split_url(b, &tb, &hb, &lb, &pb))
        return 0;
    if (ta != tb || pa != pb || la != lb)
        return 0;
    for (i = 0; i < la; i++)
        if (lower((unsigned char)ha[i]) != lower((unsigned char)hb[i]))
            return 0;
    return 1;
}
