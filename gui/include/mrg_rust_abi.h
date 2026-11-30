#pragma once

#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/* 面向后续 Rust cdylib 的会话 C ABI 预留契约。 */
typedef struct MrgSessCfg {
    uint32_t size;
    const char* host;
    uint16_t port;
    const char* user;
    const char* fprint;
    int32_t adapter;
    uint32_t width;
    uint32_t height;
    uint32_t pxfmt;
    uint8_t bands;
    uint8_t nomedia;
    uint8_t observe;
    uint8_t clipbrd;
    uint8_t hdr;
    uint8_t fullrng;
    uint8_t curtain;
    uint8_t trustnw;
} MrgSessCfg;

typedef struct MrgSessStts {
    int32_t state;
    uint64_t frames;
    uint64_t rxbytes;
    double rttms;
} MrgSessStts;

typedef void* MrgSessHnd;
typedef MrgSessHnd (*MrgOpenFn)(const MrgSessCfg* cfg);
typedef int32_t (*MrgPollFn)(MrgSessHnd hnd, MrgSessStts* out);
typedef void (*MrgStopFn)(MrgSessHnd hnd);

#ifdef __cplusplus
}
#endif
