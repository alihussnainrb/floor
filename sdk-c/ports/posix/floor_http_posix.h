/*
 * floor_transport_t's http_post for Linux and other POSIX systems: BSD sockets, and OpenSSL
 * for https:// (the system's CA certificates, with the host name checked).
 */
#ifndef FLOOR_HTTP_POSIX_H
#define FLOOR_HTTP_POSIX_H

#include <stddef.h>

#ifdef __cplusplus
extern "C" {
#endif

/* Matches floor_transport_t.http_post; `ctx` is unused. Times out after 15 s. */
int floor_http_posix_post(void *ctx, const char *url, const char *body, size_t body_len,
                          int *status, char *resp, size_t resp_cap);

#ifdef __cplusplus
}
#endif

#endif
