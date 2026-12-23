// SPDX-License-Identifier: BSD-2-Clause-Patent
// Shared 64-byte constant parameter block for @ycbcr8_to_rgba8 and @ycbcr10_to_rgba16f.
// Pure C/C++ header (no ObjC/Metal dependencies) so host accuracy tests share the exact ABI.
#pragma once

#include <stdint.h>
#include <string.h>

enum NmV2YcbcrConvertFlags : uint32_t {
    kNmYcbcrFlagSubX = 1u << 0,
    kNmYcbcrFlagSubY = 1u << 1,
    kNmYcbcrFlagApplySrgb = 1u << 2,
    kNmYcbcrFlagFullRange = 1u << 3,
};

struct NmV2YcbcrConvertParams {
    uint32_t w;
    uint32_t h;
    uint32_t p0_off_words;
    uint32_t p0_bpr_words;
    uint32_t p1_off_words;
    uint32_t p1_bpr_words;
    uint32_t p1_w;
    uint32_t p1_h;
    uint32_t dst_bpr_words;
    uint32_t flags;
    uint32_t c0; // 8b: int32 yOff; 10b: float cr_r
    uint32_t c1; // 8b: int32 cy;   10b: float cb_g
    uint32_t c2; // 8b: int32 cr_r; 10b: float cr_g
    uint32_t c3; // 8b: int32 cb_g; 10b: float cb_b
    uint32_t c4; // 8b: int32 cr_g; 10b: 0
    uint32_t c5; // 8b: int32 cb_b; 10b: 0
};

static_assert(sizeof(NmV2YcbcrConvertParams) == 64u, "NmV2YcbcrConvertParams must be 64 bytes");

static inline uint32_t nm_v2_ycbcr_f32_bits(float v) {
    uint32_t u = 0u;
    memcpy(&u, &v, sizeof(u));
    return u;
}
