#define _POSIX_C_SOURCE 200809L
#include "floor_openssl.h"

#include <fcntl.h>
#include <stdio.h>
#include <unistd.h>

#include <openssl/core_names.h>
#include <openssl/evp.h>
#include <openssl/pem.h>

int floor_openssl_load_or_create(floor_openssl_key_t *key, const char *path, int *created)
{
    FILE *f;
    EVP_PKEY *pkey = NULL;
    int fd;
    if (created)
        *created = 0;
    key->pkey = NULL;
    f = fopen(path, "r");
    if (f) {
        pkey = PEM_read_PrivateKey(f, NULL, NULL, NULL);
        fclose(f);
        if (!pkey || !EVP_PKEY_is_a(pkey, "EC")) {
            EVP_PKEY_free(pkey);
            return FLOOR_ERR_CRYPTO;
        }
        key->pkey = pkey;
        return FLOOR_OK;
    }
    pkey = EVP_PKEY_Q_keygen(NULL, NULL, "EC", "P-256");
    if (!pkey)
        return FLOOR_ERR_CRYPTO;
    fd = open(path, O_WRONLY | O_CREAT | O_EXCL, 0600);
    if (fd < 0) {
        EVP_PKEY_free(pkey);
        return FLOOR_ERR_CRYPTO;
    }
    f = fdopen(fd, "w");
    if (!f || !PEM_write_PrivateKey(f, pkey, NULL, NULL, 0, NULL, NULL)) {
        if (f)
            fclose(f);
        else
            close(fd);
        unlink(path);
        EVP_PKEY_free(pkey);
        return FLOOR_ERR_CRYPTO;
    }
    fclose(f);
    key->pkey = pkey;
    if (created)
        *created = 1;
    return FLOOR_OK;
}

static int public_key(void *ctx, uint8_t xy[64])
{
    floor_openssl_key_t *key = (floor_openssl_key_t *)ctx;
    BIGNUM *x = NULL, *y = NULL;
    int ok = EVP_PKEY_get_bn_param((EVP_PKEY *)key->pkey, OSSL_PKEY_PARAM_EC_PUB_X, &x) &&
             EVP_PKEY_get_bn_param((EVP_PKEY *)key->pkey, OSSL_PKEY_PARAM_EC_PUB_Y, &y) &&
             BN_bn2binpad(x, xy, 32) == 32 && BN_bn2binpad(y, xy + 32, 32) == 32;
    BN_free(x);
    BN_free(y);
    return ok ? 0 : -1;
}

static int sign_digest(void *ctx, const uint8_t digest[32], uint8_t rs[64])
{
    floor_openssl_key_t *key = (floor_openssl_key_t *)ctx;
    EVP_PKEY_CTX *pctx = EVP_PKEY_CTX_new((EVP_PKEY *)key->pkey, NULL);
    uint8_t der[80];
    size_t len = sizeof der;
    int ok = pctx && EVP_PKEY_sign_init(pctx) > 0 &&
             EVP_PKEY_CTX_set_signature_md(pctx, EVP_sha256()) > 0 &&
             EVP_PKEY_sign(pctx, der, &len, digest, 32) > 0;
    EVP_PKEY_CTX_free(pctx);
    if (!ok)
        return -1;
    return floor_der_to_raw(der, len, rs) == FLOOR_OK ? 0 : -1;
}

floor_signer_t floor_openssl_signer(floor_openssl_key_t *key)
{
    floor_signer_t s;
    s.ctx = key;
    s.public_key = public_key;
    s.sign_digest = sign_digest;
    return s;
}

void floor_openssl_free(floor_openssl_key_t *key)
{
    EVP_PKEY_free((EVP_PKEY *)key->pkey);
    key->pkey = NULL;
}
