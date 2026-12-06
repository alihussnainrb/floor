/*
 * The device key with mbedTLS 3.6 (ESP-IDF 5.x, Zephyr, most RTOSes).
 *
 * The key is its 32-byte private scalar. Keep it in flash (NVS on ESP32, Zephyr's settings) and
 * load it on every boot:
 *
 *     static floor_mbedtls_key_t key;
 *     uint8_t d[32];
 *     if (load_from_nvs(d) != 0) {              // first boot
 *         floor_mbedtls_generate(&key, d);       // then save d to NVS
 *     } else {
 *         floor_mbedtls_load(&key, d);
 *     }
 *     opts.signer = floor_mbedtls_signer(&key);
 */
#ifndef FLOOR_MBEDTLS_H
#define FLOOR_MBEDTLS_H

#include "floor/floor.h"

#include <mbedtls/ctr_drbg.h>
#include <mbedtls/ecp.h>
#include <mbedtls/entropy.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef struct floor_mbedtls_key {
    mbedtls_ecp_keypair keypair;
    mbedtls_entropy_context entropy;
    mbedtls_ctr_drbg_context drbg;
    int ready;
} floor_mbedtls_key_t;

/* Make a new key; writes its private scalar to `d` for you to keep. */
int floor_mbedtls_generate(floor_mbedtls_key_t *key, uint8_t d[32]);

/* Load the key kept from floor_mbedtls_generate. */
int floor_mbedtls_load(floor_mbedtls_key_t *key, const uint8_t d[32]);

floor_signer_t floor_mbedtls_signer(floor_mbedtls_key_t *key);

void floor_mbedtls_free(floor_mbedtls_key_t *key);

#ifdef __cplusplus
}
#endif

#endif
