/*
 * The device key on Linux, with OpenSSL 3 or later: a P-256 key in a PEM file only its owner
 * can read, made on first run.
 */
#ifndef FLOOR_OPENSSL_H
#define FLOOR_OPENSSL_H

#include "floor/floor.h"

#ifdef __cplusplus
extern "C" {
#endif

typedef struct floor_openssl_key {
    void *pkey; /* EVP_PKEY */
} floor_openssl_key_t;

/* Read the key at `path`, or make one there (mode 0600) when there's none. Returns FLOOR_OK,
 * or FLOOR_ERR_CRYPTO. Sets *created to 1 when it made a new key (may be NULL). */
int floor_openssl_load_or_create(floor_openssl_key_t *key, const char *path, int *created);

/* A signer for floor_options_t. */
floor_signer_t floor_openssl_signer(floor_openssl_key_t *key);

void floor_openssl_free(floor_openssl_key_t *key);

#ifdef __cplusplus
}
#endif

#endif
