#include "floor_mbedtls.h"

#include <string.h>

#include <mbedtls/base64.h>
#include <mbedtls/ecdsa.h>
#include <mbedtls/md.h>

static const char PERS[] = "floor-device";

static int setup(floor_mbedtls_key_t *key)
{
    memset(key, 0, sizeof *key);
    mbedtls_ecp_keypair_init(&key->keypair);
    mbedtls_entropy_init(&key->entropy);
    mbedtls_ctr_drbg_init(&key->drbg);
    key->ready = 1;
    return mbedtls_ctr_drbg_seed(&key->drbg, mbedtls_entropy_func, &key->entropy,
                                 (const unsigned char *)PERS, sizeof PERS - 1) == 0
               ? FLOOR_OK
               : FLOOR_ERR_CRYPTO;
}

int floor_mbedtls_generate(floor_mbedtls_key_t *key, uint8_t d[32])
{
    size_t len = 0;
    if (setup(key) != FLOOR_OK ||
        mbedtls_ecp_gen_key(MBEDTLS_ECP_DP_SECP256R1, &key->keypair, mbedtls_ctr_drbg_random,
                            &key->drbg) != 0 ||
        mbedtls_ecp_write_key_ext(&key->keypair, &len, d, 32) != 0 || len != 32) {
        floor_mbedtls_free(key);
        return FLOOR_ERR_CRYPTO;
    }
    return FLOOR_OK;
}

int floor_mbedtls_load(floor_mbedtls_key_t *key, const uint8_t d[32])
{
    if (setup(key) != FLOOR_OK ||
        mbedtls_ecp_read_key(MBEDTLS_ECP_DP_SECP256R1, &key->keypair, d, 32) != 0 ||
        mbedtls_ecp_keypair_calc_public(&key->keypair, mbedtls_ctr_drbg_random, &key->drbg) !=
            0) {
        floor_mbedtls_free(key);
        return FLOOR_ERR_CRYPTO;
    }
    return FLOOR_OK;
}

static int public_key(void *ctx, uint8_t xy[64])
{
    floor_mbedtls_key_t *key = (floor_mbedtls_key_t *)ctx;
    uint8_t point[65];
    size_t len = 0;
    if (mbedtls_ecp_write_public_key(&key->keypair, MBEDTLS_ECP_PF_UNCOMPRESSED, &len, point,
                                     sizeof point) != 0 ||
        len != 65 || point[0] != 0x04)
        return -1;
    memcpy(xy, point + 1, 64);
    return 0;
}

static int sign_digest(void *ctx, const uint8_t digest[32], uint8_t rs[64])
{
    floor_mbedtls_key_t *key = (floor_mbedtls_key_t *)ctx;
    uint8_t der[MBEDTLS_ECDSA_MAX_LEN];
    size_t len = 0;
    if (mbedtls_ecdsa_write_signature(&key->keypair, MBEDTLS_MD_SHA256, digest, 32, der,
                                      sizeof der, &len, mbedtls_ctr_drbg_random,
                                      &key->drbg) != 0)
        return -1;
    return floor_der_to_raw(der, len, rs) == FLOOR_OK ? 0 : -1;
}

floor_signer_t floor_mbedtls_signer(floor_mbedtls_key_t *key)
{
    floor_signer_t s;
    s.ctx = key;
    s.public_key = public_key;
    s.sign_digest = sign_digest;
    return s;
}

void floor_mbedtls_free(floor_mbedtls_key_t *key)
{
    if (!key->ready)
        return;
    mbedtls_ecp_keypair_free(&key->keypair);
    mbedtls_ctr_drbg_free(&key->drbg);
    mbedtls_entropy_free(&key->entropy);
    key->ready = 0;
}

int floor_mbedtls_verify_digest(const uint8_t pub_xy[64], const uint8_t digest[32],
                                const char *signature_b64)
{
    mbedtls_ecp_keypair kp;
    mbedtls_ecp_group grp;
    mbedtls_ecp_point q;
    uint8_t point[65], der[MBEDTLS_ECDSA_MAX_LEN];
    size_t der_len = 0;
    int ok;
    if (!pub_xy || !digest || !signature_b64 ||
        mbedtls_base64_decode(der, sizeof der, &der_len, (const unsigned char *)signature_b64,
                              strlen(signature_b64)) != 0)
        return FLOOR_ERR_ARG;
    point[0] = 0x04;
    memcpy(point + 1, pub_xy, 64);
    mbedtls_ecp_keypair_init(&kp);
    mbedtls_ecp_group_init(&grp);
    mbedtls_ecp_point_init(&q);
    ok = mbedtls_ecp_group_load(&grp, MBEDTLS_ECP_DP_SECP256R1) == 0 &&
         mbedtls_ecp_point_read_binary(&grp, &q, point, sizeof point) == 0 &&
         mbedtls_ecp_set_public_key(MBEDTLS_ECP_DP_SECP256R1, &kp, &q) == 0 &&
         mbedtls_ecdsa_read_signature(&kp, digest, 32, der, der_len) == 0;
    mbedtls_ecp_point_free(&q);
    mbedtls_ecp_group_free(&grp);
    mbedtls_ecp_keypair_free(&kp);
    return ok ? FLOOR_OK : FLOOR_ERR_CRYPTO;
}
