#define _POSIX_C_SOURCE 200809L
#include "floor_http_posix.h"

#include <netdb.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <strings.h>
#include <sys/socket.h>
#include <sys/time.h>
#include <unistd.h>

#include <openssl/ssl.h>
#include <openssl/x509v3.h>

#define MAX_RESPONSE (64 * 1024)

typedef struct {
    int fd;
    SSL_CTX *ctx;
    SSL *ssl;
} conn_t;

static int conn_write(conn_t *c, const char *p, size_t n)
{
    while (n) {
        long w = c->ssl ? SSL_write(c->ssl, p, (int)n) : (long)send(c->fd, p, n, 0);
        if (w <= 0)
            return -1;
        p += w;
        n -= (size_t)w;
    }
    return 0;
}

static long conn_read(conn_t *c, char *p, size_t n)
{
    if (c->ssl) {
        int r = SSL_read(c->ssl, p, (int)n);
        if (r <= 0) {
            int e = SSL_get_error(c->ssl, r);
            return e == SSL_ERROR_ZERO_RETURN ? 0 : -1;
        }
        return r;
    }
    return (long)recv(c->fd, p, n, 0);
}

static void conn_close(conn_t *c)
{
    if (c->ssl) {
        SSL_shutdown(c->ssl);
        SSL_free(c->ssl);
    }
    if (c->ctx)
        SSL_CTX_free(c->ctx);
    if (c->fd >= 0)
        close(c->fd);
}

static int dial(const char *host, const char *port)
{
    struct addrinfo hints, *res, *ai;
    struct timeval tv = {15, 0};
    int fd = -1;
    memset(&hints, 0, sizeof hints);
    hints.ai_socktype = SOCK_STREAM;
    if (getaddrinfo(host, port, &hints, &res) != 0)
        return -1;
    for (ai = res; ai; ai = ai->ai_next) {
        fd = socket(ai->ai_family, ai->ai_socktype, ai->ai_protocol);
        if (fd < 0)
            continue;
        setsockopt(fd, SOL_SOCKET, SO_RCVTIMEO, &tv, sizeof tv);
        setsockopt(fd, SOL_SOCKET, SO_SNDTIMEO, &tv, sizeof tv);
        if (connect(fd, ai->ai_addr, ai->ai_addrlen) == 0)
            break;
        close(fd);
        fd = -1;
    }
    freeaddrinfo(res);
    return fd;
}

static int start_tls(conn_t *c, const char *host)
{
    c->ctx = SSL_CTX_new(TLS_client_method());
    if (!c->ctx || SSL_CTX_set_default_verify_paths(c->ctx) != 1)
        return -1;
    SSL_CTX_set_verify(c->ctx, SSL_VERIFY_PEER, NULL);
    c->ssl = SSL_new(c->ctx);
    if (!c->ssl || SSL_set_fd(c->ssl, c->fd) != 1 ||
        SSL_set_tlsext_host_name(c->ssl, host) != 1 ||
        X509_VERIFY_PARAM_set1_host(SSL_get0_param(c->ssl), host, 0) != 1)
        return -1;
    return SSL_connect(c->ssl) == 1 ? 0 : -1;
}

/* Undo chunked transfer coding in place; returns the body's length, or -1. */
static long dechunk(char *body, size_t len)
{
    char *in = body, *out = body, *end = body + len;
    for (;;) {
        char *eol;
        unsigned long n;
        eol = strstr(in, "\r\n");
        if (!eol || eol >= end)
            return -1;
        n = strtoul(in, NULL, 16);
        in = eol + 2;
        if (n == 0)
            return out - body;
        if ((size_t)(end - in) < n + 2)
            return -1;
        memmove(out, in, n);
        out += n;
        in += n + 2;
    }
}

int floor_http_posix_post(void *ctx, const char *url, const char *body, size_t body_len,
                          int *status, char *resp, size_t resp_cap)
{
    char host[256], port[8], head[512];
    const char *p, *path, *host_end;
    char *raw = NULL, *hdr_end, *b;
    size_t got = 0, host_len;
    long n, blen;
    int tls, hn, rc = -1;
    conn_t c = {-1, NULL, NULL};
    (void)ctx;

    if (strncmp(url, "https://", 8) == 0) {
        tls = 1;
        p = url + 8;
    } else if (strncmp(url, "http://", 7) == 0) {
        tls = 0;
        p = url + 7;
    } else {
        return -1;
    }
    path = strchr(p, '/');
    if (!path)
        path = "/";
    host_end = p;
    while (*host_end && *host_end != '/' && *host_end != ':')
        host_end++;
    host_len = (size_t)(host_end - p);
    if (host_len == 0 || host_len >= sizeof host)
        return -1;
    memcpy(host, p, host_len);
    host[host_len] = '\0';
    if (*host_end == ':') {
        size_t pl = strcspn(host_end + 1, "/");
        if (pl == 0 || pl >= sizeof port)
            return -1;
        memcpy(port, host_end + 1, pl);
        port[pl] = '\0';
    } else {
        strcpy(port, tls ? "443" : "80");
    }

    c.fd = dial(host, port);
    if (c.fd < 0)
        return -1;
    if (tls && start_tls(&c, host) != 0)
        goto done;
    hn = snprintf(head, sizeof head,
                  "POST %s HTTP/1.1\r\nHost: %s\r\nContent-Type: application/json\r\n"
                  "Accept: application/json\r\nUser-Agent: floor-device-c\r\n"
                  "Content-Length: %zu\r\nConnection: close\r\n\r\n",
                  path, host, body_len);
    if (hn < 0 || (size_t)hn >= sizeof head)
        goto done;
    if (conn_write(&c, head, (size_t)hn) != 0 || conn_write(&c, body, body_len) != 0)
        goto done;

    raw = malloc(MAX_RESPONSE + 1);
    if (!raw)
        goto done;
    while (got < MAX_RESPONSE && (n = conn_read(&c, raw + got, MAX_RESPONSE - got)) > 0)
        got += (size_t)n;
    raw[got] = '\0';
    if (sscanf(raw, "HTTP/1.%*d %d", status) != 1)
        goto done;
    hdr_end = strstr(raw, "\r\n\r\n");
    if (!hdr_end)
        goto done;
    *hdr_end = '\0';
    b = hdr_end + 4;
    blen = (long)(got - (size_t)(b - raw));
    {
        /* Look for "Transfer-Encoding: chunked" among the headers. */
        char *line = strstr(raw, "\r\n");
        while (line) {
            char *next;
            line += 2;
            next = strstr(line, "\r\n");
            if (next)
                *next = '\0';
            if (strncasecmp(line, "transfer-encoding:", 18) == 0 && strstr(line, "chunked")) {
                blen = dechunk(b, (size_t)blen);
                break;
            }
            if (next)
                *next = '\r';
            line = next;
        }
    }
    if (blen < 0)
        goto done;
    if ((size_t)blen >= resp_cap)
        blen = (long)resp_cap - 1;
    memcpy(resp, b, (size_t)blen);
    resp[blen] = '\0';
    rc = 0;
done:
    free(raw);
    conn_close(&c);
    return rc;
}
