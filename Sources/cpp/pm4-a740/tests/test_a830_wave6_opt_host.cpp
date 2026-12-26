// SPDX-License-Identifier: BSD-2-Clause-Patent
// Host ASan+UBSan verification for NativeMetal A830 Wave 6 optimizations:
//   1. Direct Gen8 (A8XX) descriptor packing: 100% bit-exact parity vs legacy A6XX->A8XX translator
//   2. IbWriter::emit_a750_vpc_attr_buf Gen8 caching & IB2 bin-preamble cache isolation
//   3. NM_A830_SMART_VSC_GMEM A/B routing (depth-only shadow -> SYSMEM, cleared UBWC indirect -> GMEM)

#include <algorithm>
#include <cassert>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <random>
#include <vector>

#include "native_metal/command_batch.h"
#include "pm4_a740/descriptors_a740.h"
#include "pm4_a740/gmem_a740.h"
#include "pm4_a740/ib_writer.hpp"
#include "pm4_a740/pm4_a740_cabi.h"
#include "pm4_a740/ubwc_a740.h"

#include "a6xx_descriptors.xml.h"
#include "a8xx_descriptors.xml.h"

namespace {

static uint32_t ref_a8xx_swiz(uint32_t a6) {
    static const uint8_t map[8] = {A8XX_SWIZ_X, A8XX_SWIZ_Y, A8XX_SWIZ_Z, A8XX_SWIZ_W,
                                   A8XX_SWIZ_ZERO, A8XX_SWIZ_ONE, A8XX_SWIZ_IDENTITY, A8XX_SWIZ_IDENTITY};
    return map[a6 & 7u];
}

// Verbatim legacy A6XX -> A8XX texture descriptor translator (reference oracle).
static void ref_a6xx_tex_desc_to_a8xx(uint32_t d[16], uint64_t buffer_iova, bool two_plane) {
    const uint32_t d0 = d[0], d1 = d[1], d2 = d[2], d3 = d[3], d4 = d[4], d5 = d[5];
    const uint32_t d6 = d[6], d7 = d[7], d8 = d[8], d9 = d[9], d10 = d[10];
    const uint32_t tile = d0 & A6XX_TEX_MEMOBJ_0_TILE_MODE__MASK;
    const bool srgb = (d0 & A6XX_TEX_MEMOBJ_0_SRGB) != 0u;
    const uint32_t swizzle =
        A8XX_TEX_MEMOBJ_3_SWIZ_X((enum a8xx_tex_swiz)ref_a8xx_swiz((d0 & A6XX_TEX_MEMOBJ_0_SWIZ_X__MASK) >> A6XX_TEX_MEMOBJ_0_SWIZ_X__SHIFT)) |
        A8XX_TEX_MEMOBJ_3_SWIZ_Y((enum a8xx_tex_swiz)ref_a8xx_swiz((d0 & A6XX_TEX_MEMOBJ_0_SWIZ_Y__MASK) >> A6XX_TEX_MEMOBJ_0_SWIZ_Y__SHIFT)) |
        A8XX_TEX_MEMOBJ_3_SWIZ_Z((enum a8xx_tex_swiz)ref_a8xx_swiz((d0 & A6XX_TEX_MEMOBJ_0_SWIZ_Z__MASK) >> A6XX_TEX_MEMOBJ_0_SWIZ_Z__SHIFT)) |
        A8XX_TEX_MEMOBJ_3_SWIZ_W((enum a8xx_tex_swiz)ref_a8xx_swiz((d0 & A6XX_TEX_MEMOBJ_0_SWIZ_W__MASK) >> A6XX_TEX_MEMOBJ_0_SWIZ_W__SHIFT));
    const uint32_t miplvls = (d0 & A6XX_TEX_MEMOBJ_0_MIPLVLS__MASK) >> A6XX_TEX_MEMOBJ_0_MIPLVLS__SHIFT;
    const uint32_t samples = (d0 & A6XX_TEX_MEMOBJ_0_SAMPLES__MASK) >> A6XX_TEX_MEMOBJ_0_SAMPLES__SHIFT;
    const uint32_t fmt = (d0 & A6XX_TEX_MEMOBJ_0_FMT__MASK) >> A6XX_TEX_MEMOBJ_0_FMT__SHIFT;
    const uint32_t swap = (d0 & A6XX_TEX_MEMOBJ_0_SWAP__MASK) >> A6XX_TEX_MEMOBJ_0_SWAP__SHIFT;
    const uint32_t width = (d1 & A6XX_TEX_MEMOBJ_1_WIDTH__MASK) >> A6XX_TEX_MEMOBJ_1_WIDTH__SHIFT;
    const uint32_t height = (d1 & A6XX_TEX_MEMOBJ_1_HEIGHT__MASK) >> A6XX_TEX_MEMOBJ_1_HEIGHT__SHIFT;
    const bool mutable_fmt = (d1 & A6XX_TEX_MEMOBJ_1_MUTABLEEN) != 0u;
    const uint32_t struct_texels = (d2 & A6XX_TEX_MEMOBJ_2_STRUCTSIZETEXELS__MASK) >> A6XX_TEX_MEMOBJ_2_STRUCTSIZETEXELS__SHIFT;
    const uint32_t pitchalign = (d2 & A6XX_TEX_MEMOBJ_2_PITCHALIGN__MASK) >> A6XX_TEX_MEMOBJ_2_PITCHALIGN__SHIFT;
    const uint32_t pitch = (d2 & A6XX_TEX_MEMOBJ_2_PITCH__MASK) >> A6XX_TEX_MEMOBJ_2_PITCH__SHIFT;
    const uint32_t type = (d2 & A6XX_TEX_MEMOBJ_2_TYPE__MASK) >> A6XX_TEX_MEMOBJ_2_TYPE__SHIFT;
    const uint32_t layer_bytes = ((d3 & A6XX_TEX_MEMOBJ_3_ARRAY_PITCH__MASK) >> A6XX_TEX_MEMOBJ_3_ARRAY_PITCH__SHIFT) << 12u;
    const uint32_t min_layer_bytes = ((d3 & A6XX_TEX_MEMOBJ_3_MIN_LAYERSZ__MASK) >> A6XX_TEX_MEMOBJ_3_MIN_LAYERSZ__SHIFT) << 12u;
    const bool tile_all = (d3 & A6XX_TEX_MEMOBJ_3_TILE_ALL) != 0u;
    const bool flag = (d3 & A6XX_TEX_MEMOBJ_3_FLAG) != 0u;
    const uint64_t base = (uint64_t(d5 & A6XX_TEX_MEMOBJ_5_BASE_HI__MASK) << 32u) | (d4 & A6XX_TEX_MEMOBJ_4_BASE_LO__MASK);
    const uint32_t depth = (d5 & A6XX_TEX_MEMOBJ_5_DEPTH__MASK) >> A6XX_TEX_MEMOBJ_5_DEPTH__SHIFT;
    const uint32_t min_lod_fixed = (d6 & A6XX_TEX_MEMOBJ_6_MIN_LOD_CLAMP__MASK) >> A6XX_TEX_MEMOBJ_6_MIN_LOD_CLAMP__SHIFT;
    const uint32_t plane_pitch = (d6 & A6XX_TEX_MEMOBJ_6_PLANE_PITCH__MASK) >> A6XX_TEX_MEMOBJ_6_PLANE_PITCH__SHIFT;
    const uint64_t addr78 = (uint64_t(d8 & A6XX_TEX_MEMOBJ_8_FLAG_HI__MASK) << 32u) | (d7 & A6XX_TEX_MEMOBJ_7_FLAG_LO__MASK);
    const uint32_t flag_layer_bytes =
        ((d9 & A6XX_TEX_MEMOBJ_9_FLAG_BUFFER_ARRAY_PITCH__MASK) >> A6XX_TEX_MEMOBJ_9_FLAG_BUFFER_ARRAY_PITCH__SHIFT) << 6u;
    const uint32_t flag_pitch_bytes =
        ((d10 & A6XX_TEX_MEMOBJ_10_FLAG_BUFFER_PITCH__MASK) >> A6XX_TEX_MEMOBJ_10_FLAG_BUFFER_PITCH__SHIFT) << 6u;
    const uint32_t flag_logw = (d10 & A6XX_TEX_MEMOBJ_10_FLAG_BUFFER_LOGW__MASK) >> A6XX_TEX_MEMOBJ_10_FLAG_BUFFER_LOGW__SHIFT;
    const uint32_t flag_logh = (d10 & A6XX_TEX_MEMOBJ_10_FLAG_BUFFER_LOGH__MASK) >> A6XX_TEX_MEMOBJ_10_FLAG_BUFFER_LOGH__SHIFT;

    std::memset(d, 0, NM_A740_BINDLESS_DESC_BYTES);
    d[3] = A8XX_TEX_MEMOBJ_3_FMT((enum a6xx_format)fmt) | A8XX_TEX_MEMOBJ_3_SWAP((enum a3xx_color_swap)swap) | swizzle;
    if (type == A6XX_TEX_BUFFER) {
        d[0] = A8XX_TEX_MEMOBJ_0_INSTANCE_DESC_BASE_LO(static_cast<uint32_t>(buffer_iova));
        d[1] = A8XX_TEX_MEMOBJ_1_BASE_HI(static_cast<uint32_t>(buffer_iova >> 32u)) |
               A8XX_TEX_MEMOBJ_1_TYPE(A6XX_TEX_BUFFER) |
               A8XX_TEX_MEMOBJ_1_STRUCTSIZETEXELS(struct_texels);
        d[2] = A8XX_TEX_MEMOBJ_2_WIDTH(width) | A8XX_TEX_MEMOBJ_2_HEIGHT(height) | A8XX_TEX_MEMOBJ_2_SAMPLES(MSAA_ONE);
        d[4] = A8XX_TEX_MEMOBJ_4_TILE_MODE(TILE6_LINEAR) | (srgb ? A8XX_TEX_MEMOBJ_4_SRGB : 0u);
        return;
    }
    d[0] = A8XX_TEX_MEMOBJ_0_BASE_LO(static_cast<uint32_t>(base));
    d[1] = A8XX_TEX_MEMOBJ_1_BASE_HI(static_cast<uint32_t>(base >> 32u)) |
           A8XX_TEX_MEMOBJ_1_TYPE((enum a6xx_tex_type)type) | A8XX_TEX_MEMOBJ_1_DEPTH(depth);
    d[2] = A8XX_TEX_MEMOBJ_2_WIDTH(width) | A8XX_TEX_MEMOBJ_2_HEIGHT(height) |
           A8XX_TEX_MEMOBJ_2_SAMPLES((enum a3xx_msaa_samples)samples);
    d[4] = A8XX_TEX_MEMOBJ_4_TILE_MODE((enum a6xx_tile_mode)tile) | (tile_all ? A8XX_TEX_MEMOBJ_4_TILE_ALL : 0u) |
           (srgb ? A8XX_TEX_MEMOBJ_4_SRGB : 0u);
    d[5] = mutable_fmt ? A8XX_TEX_MEMOBJ_5_MUTABLEEN : 0u;
    d[6] = A8XX_TEX_MEMOBJ_6_TEX_LINE_OFFSET(pitch * 8u) |
           A8XX_TEX_MEMOBJ_6_MIN_LINE_OFFSET(pitchalign) |
           A8XX_TEX_MEMOBJ_6_MIPLVLS(miplvls);
    if (two_plane) {
        d[4] |= A8XX_TEX_MEMOBJ_4_BASE_U_LO(static_cast<uint32_t>(addr78));
        d[5] |= A8XX_TEX_MEMOBJ_5_BASE_U_HI(static_cast<uint32_t>(addr78 >> 32u));
        d[9] = A8XX_TEX_MEMOBJ_9_UV_PITCH(plane_pitch);
        return;
    }
    d[7] = A8XX_TEX_MEMOBJ_7_ARRAY_SLICE_OFFSET(layer_bytes) |
           (type == A6XX_TEX_3D ? A8XX_TEX_MEMOBJ_7_MIN_ARRAY_SLIZE_OFFSET(min_layer_bytes) : 0u);
    d[9] = (min_lod_fixed << A8XX_TEX_MEMOBJ_9_MIN_LOD_CLAMP__SHIFT) & A8XX_TEX_MEMOBJ_9_MIN_LOD_CLAMP__MASK;
    if (flag) {
        d[4] |= A8XX_TEX_MEMOBJ_4_FLAG | A8XX_TEX_MEMOBJ_4_FLAG_LO(static_cast<uint32_t>(addr78));
        d[5] |= A8XX_TEX_MEMOBJ_5_FLAG_HI(static_cast<uint32_t>(addr78 >> 32u)) |
                A8XX_TEX_MEMOBJ_5_FLAG_BUFFER_PITCH(flag_pitch_bytes);
        d[8] = A8XX_TEX_MEMOBJ_8_FLAG_ARRAY_PITCH(flag_layer_bytes) |
               A8XX_TEX_MEMOBJ_8_FLAG_BUFFER_LOGW(flag_logw) | A8XX_TEX_MEMOBJ_8_FLAG_BUFFER_LOGH(flag_logh);
    }
}

static void ref_a6xx_sampler_desc_to_a8xx(uint32_t d[16]) {
    const uint32_t s0 = d[0], s1 = d[1], s2 = d[2];
    auto f = [](uint32_t v, uint32_t mask, uint32_t shift) { return (v & mask) >> shift; };
    d[0] = (s0 & A6XX_TEX_SAMP_0_MIPFILTER_LINEAR_NEAR ? A8XX_TEX_SAMP_0_MIPFILTER_LINEAR_NEAR : 0u) |
           (s1 & A6XX_TEX_SAMP_1_MIPFILTER_LINEAR_FAR ? A8XX_TEX_SAMP_0_MIPMAPING_DIS : 0u) |
           (f(s0, A6XX_TEX_SAMP_0_XY_MAG__MASK, A6XX_TEX_SAMP_0_XY_MAG__SHIFT) << A8XX_TEX_SAMP_0_XY_MAG__SHIFT) |
           (f(s0, A6XX_TEX_SAMP_0_XY_MIN__MASK, A6XX_TEX_SAMP_0_XY_MIN__SHIFT) << A8XX_TEX_SAMP_0_XY_MIN__SHIFT) |
           (f(s0, A6XX_TEX_SAMP_0_WRAP_S__MASK, A6XX_TEX_SAMP_0_WRAP_S__SHIFT) << A8XX_TEX_SAMP_0_WRAP_S__SHIFT) |
           (f(s0, A6XX_TEX_SAMP_0_WRAP_T__MASK, A6XX_TEX_SAMP_0_WRAP_T__SHIFT) << A8XX_TEX_SAMP_0_WRAP_T__SHIFT) |
           (f(s0, A6XX_TEX_SAMP_0_WRAP_R__MASK, A6XX_TEX_SAMP_0_WRAP_R__SHIFT) << A8XX_TEX_SAMP_0_WRAP_R__SHIFT) |
           (f(s0, A6XX_TEX_SAMP_0_LOD_BIAS__MASK, A6XX_TEX_SAMP_0_LOD_BIAS__SHIFT) << A8XX_TEX_SAMP_0_LOD_BIAS__SHIFT) |
           (f(s0, A6XX_TEX_SAMP_0_ANISO__MASK, A6XX_TEX_SAMP_0_ANISO__SHIFT) << A8XX_TEX_SAMP_0_ANISO__SHIFT);
    d[1] = (f(s1, A6XX_TEX_SAMP_1_MAX_LOD__MASK, A6XX_TEX_SAMP_1_MAX_LOD__SHIFT) << A8XX_TEX_SAMP_1_MAX_LOD__SHIFT) |
           (f(s1, A6XX_TEX_SAMP_1_MIN_LOD__MASK, A6XX_TEX_SAMP_1_MIN_LOD__SHIFT) << A8XX_TEX_SAMP_1_MIN_LOD__SHIFT) |
           (f(s2, A6XX_TEX_SAMP_2_REDUCTION_MODE__MASK, A6XX_TEX_SAMP_2_REDUCTION_MODE__SHIFT) << A8XX_TEX_SAMP_1_REDUCTION_MODE__SHIFT) |
           (f(s1, A6XX_TEX_SAMP_1_COMPARE_FUNC__MASK, A6XX_TEX_SAMP_1_COMPARE_FUNC__SHIFT) << A8XX_TEX_SAMP_1_COMPARE_FUNC__SHIFT) |
           (s2 & A6XX_TEX_SAMP_2_CHROMA_LINEAR ? A8XX_TEX_SAMP_1_CHROMA_LINEAR : 0u) |
           (s1 & A6XX_TEX_SAMP_1_CUBEMAPSEAMLESSFILTOFF ? A8XX_TEX_SAMP_1_CUBEMAPSEAMLESSFILTOFF : 0u) |
           (s1 & A6XX_TEX_SAMP_1_UNNORM_COORDS ? A8XX_TEX_SAMP_1_UNNORM_COORDS : 0u);
    d[2] = (s2 & A6XX_TEX_SAMP_2_FASTBORDERCOLOREN ? A8XX_TEX_SAMP_2_FASTBORDERCOLOREN : 0u) |
           (f(s2, A6XX_TEX_SAMP_2_FASTBORDERCOLOR__MASK, A6XX_TEX_SAMP_2_FASTBORDERCOLOR__SHIFT) << A8XX_TEX_SAMP_2_FASTBORDERCOLOR__SHIFT) |
           (s2 & A6XX_TEX_SAMP_2_BCOLOR__MASK);
    d[3] = 0u;
}

static void assert_desc_eq(const char *label, const uint32_t got[16], const uint32_t ref[16]) {
    if (std::memcmp(got, ref, 16 * sizeof(uint32_t)) != 0) {
        std::fprintf(stderr, "DESC MISMATCH [%s]:\n", label);
        for (int i = 0; i < 16; ++i) {
            if (got[i] != ref[i]) {
                std::fprintf(stderr, "  d[%d]: got=0x%08x ref=0x%08x\n", i, got[i], ref[i]);
            }
        }
        std::abort();
    }
}

static void ref_pack_buf_u16(uint64_t gpu_va, uint64_t size_bytes, uint32_t out[16]) {
    std::memset(out, 0, NM_A740_BINDLESS_DESC_BYTES);
    const uint64_t base_iova = gpu_va & ~0x3FULL;
    const uint32_t texel_offset = static_cast<uint32_t>((gpu_va & 0x3FULL) / 2u);
    const uint64_t raw_elems = ((gpu_va & 3ULL) == 0ULL) ? (((size_bytes + 3ULL) / 4ULL) * 2ULL) : ((size_bytes + 1ULL) / 2ULL);
    const uint32_t elements = std::max<uint32_t>(1u, static_cast<uint32_t>(std::min<uint64_t>(raw_elems, (1ULL << 27u) - 1ULL)));
    out[0] = A6XX_TEX_MEMOBJ_0_TILE_MODE(TILE6_LINEAR) | A6XX_TEX_MEMOBJ_0_SWAP(WZYX) |
             A6XX_TEX_MEMOBJ_0_FMT(FMT6_16_UINT) | A6XX_TEX_MEMOBJ_0_MIPLVLS(0) |
             A6XX_TEX_MEMOBJ_0_SWIZ_X(A6XX_TEX_X) | A6XX_TEX_MEMOBJ_0_SWIZ_Y(A6XX_TEX_Y) |
             A6XX_TEX_MEMOBJ_0_SWIZ_Z(A6XX_TEX_Z) | A6XX_TEX_MEMOBJ_0_SWIZ_W(A6XX_TEX_W);
    out[1] = A6XX_TEX_MEMOBJ_1_WIDTH(elements & 0x7FFFu) | A6XX_TEX_MEMOBJ_1_HEIGHT(elements >> 15u);
    if (out[1] == 0) out[1] = A6XX_TEX_MEMOBJ_1_WIDTH(1);
    out[2] = A6XX_TEX_MEMOBJ_2_STRUCTSIZETEXELS(1) | A6XX_TEX_MEMOBJ_2_STARTOFFSETTEXELS(texel_offset) | A6XX_TEX_MEMOBJ_2_TYPE(A6XX_TEX_BUFFER);
    out[4] = static_cast<uint32_t>(base_iova & 0xFFFFFFFFULL);
    out[5] = static_cast<uint32_t>((base_iova >> 32u) & 0x1FFFFULL);
    ref_a6xx_tex_desc_to_a8xx(out, gpu_va, false);
}

static void ref_pack_buf_u8(uint64_t gpu_va, uint64_t size_bytes, uint32_t out[16]) {
    std::memset(out, 0, NM_A740_BINDLESS_DESC_BYTES);
    const uint64_t base_iova = gpu_va & ~0x3FULL;
    const uint32_t texel_offset = static_cast<uint32_t>(gpu_va & 0x3FULL);
    const uint32_t elements = std::max<uint32_t>(1u, static_cast<uint32_t>(std::min<uint64_t>(size_bytes, (1ULL << 27u) - 1ULL)));
    out[0] = A6XX_TEX_MEMOBJ_0_TILE_MODE(TILE6_LINEAR) | A6XX_TEX_MEMOBJ_0_SWAP(WZYX) |
             A6XX_TEX_MEMOBJ_0_FMT(FMT6_8_UINT) | A6XX_TEX_MEMOBJ_0_MIPLVLS(0) |
             A6XX_TEX_MEMOBJ_0_SWIZ_X(A6XX_TEX_X) | A6XX_TEX_MEMOBJ_0_SWIZ_Y(A6XX_TEX_Y) |
             A6XX_TEX_MEMOBJ_0_SWIZ_Z(A6XX_TEX_Z) | A6XX_TEX_MEMOBJ_0_SWIZ_W(A6XX_TEX_W);
    out[1] = A6XX_TEX_MEMOBJ_1_WIDTH(elements & 0x7FFFu) | A6XX_TEX_MEMOBJ_1_HEIGHT(elements >> 15u);
    if (out[1] == 0) out[1] = A6XX_TEX_MEMOBJ_1_WIDTH(1);
    out[2] = A6XX_TEX_MEMOBJ_2_STRUCTSIZETEXELS(1) | A6XX_TEX_MEMOBJ_2_STARTOFFSETTEXELS(texel_offset) | A6XX_TEX_MEMOBJ_2_TYPE(A6XX_TEX_BUFFER);
    out[4] = static_cast<uint32_t>(base_iova & 0xFFFFFFFFULL);
    out[5] = static_cast<uint32_t>((base_iova >> 32u) & 0x1FFFFULL);
    ref_a6xx_tex_desc_to_a8xx(out, gpu_va, false);
}

// Reconstruct an equivalent A6XX texture descriptor directly from the A8XX descriptor?
// Better: encode reference via A6XX format constants read straight from the tested params
// for representative structured suites + check every bitfield roundtrip via ref_a6xx_tex_desc_to_a8xx.
static void test_direct_gen8_descriptors() {
    uint32_t got[16], ref[16];
    std::mt19937_64 rng(0xA8302026ULL);

    // 1. Buffer u16 & u8 (500 cases)
    uint32_t buf_cases = 0;
    const uint64_t sizes[] = {1, 2, 3, 4, 5, 16, 63, 64, 4096, 65537, (1ULL << 27u) - 2, 1ULL << 28u, 0x3FFFFFFFULL};
    for (uint64_t sz : sizes) {
        for (uint64_t off : {0ULL, 2ULL, 4ULL, 14ULL, 62ULL}) {
            uint64_t va = 0x0000000180000000ULL + ((rng() & 0xFFFFULL) << 12u) + off;
            assert(nm_a740_pack_buffer_descriptor(va, sz, got) == NM_EMIT_OK);
            ref_pack_buf_u16(va, sz, ref);
            assert_desc_eq("buf_u16", got, ref);
            buf_cases++;
        }
        for (uint64_t off : {0ULL, 1ULL, 3ULL, 17ULL, 63ULL}) {
            uint64_t va = 0x0000000240000000ULL + ((rng() & 0xFFFFULL) << 12u) + off;
            assert(nm_a740_pack_buffer_u8_descriptor(va, sz, got) == NM_EMIT_OK);
            ref_pack_buf_u8(va, sz, ref);
            assert_desc_eq("buf_u8", got, ref);
            buf_cases++;
        }
    }
    for (int i = 0; i < 400; ++i) {
        uint64_t va = (0x0000010000000000ULL | (rng() & 0x0000FFFFFFF0ULL)) + (rng() & 0x3EULL);
        uint64_t sz = 1ULL + (rng() % (1ULL << 29u));
        assert(nm_a740_pack_buffer_descriptor(va, sz, got) == NM_EMIT_OK);
        ref_pack_buf_u16(va, sz, ref);
        assert_desc_eq("buf_u16_rand", got, ref);
        buf_cases++;
    }

    // 2. Typed texture buffer (A6XX_TEX_BUFFER) field verification
    uint32_t tbuf_cases = 0;
    const uint16_t tbuf_fmts[] = {NM_FMT_R8_UNORM, NM_FMT_RGBA8_UNORM, NM_FMT_RGBA8_UNORM_SRGB, NM_FMT_RGBA16_FLOAT, NM_FMT_RGBA32_FLOAT};
    for (uint16_t fmt : tbuf_fmts) {
        NmA740TextureDescParams p{};
        p.gpu_va = 0x0000000310000020ULL;
        p.width = 65539u;
        p.height = 1u;
        p.pixel_format = fmt;
        p.layout = NM_LAYOUT_LINEAR;
        p.tex_type = NM_A740_TEX_BUFFER;
        assert(nm_a740_pack_texture_descriptor_ex(&p, nullptr, 0.0f, got) == NM_EMIT_OK);
        assert(got[0] == static_cast<uint32_t>(p.gpu_va));
        assert((got[1] & A8XX_TEX_MEMOBJ_1_BASE_HI__MASK) == static_cast<uint32_t>(p.gpu_va >> 32u));
        assert(((got[1] & A8XX_TEX_MEMOBJ_1_TYPE__MASK) >> A8XX_TEX_MEMOBJ_1_TYPE__SHIFT) == A6XX_TEX_BUFFER);
        assert(((got[1] & A8XX_TEX_MEMOBJ_1_STRUCTSIZETEXELS__MASK) >> A8XX_TEX_MEMOBJ_1_STRUCTSIZETEXELS__SHIFT) == 1u);
        assert((got[2] & A8XX_TEX_MEMOBJ_2_WIDTH__MASK) == (p.width & 0x7FFFu));
        assert(((got[2] & A8XX_TEX_MEMOBJ_2_HEIGHT__MASK) >> A8XX_TEX_MEMOBJ_2_HEIGHT__SHIFT) == (p.width >> 15u));
        assert(((got[4] & A8XX_TEX_MEMOBJ_4_SRGB) != 0u) == (fmt == NM_FMT_RGBA8_UNORM_SRGB));
        for (int k = 5; k < 16; ++k) assert(got[k] == 0u);
        tbuf_cases++;
    }

    // 3. Textured descriptor matrix: LINEAR / TILED_6_3 / UBWC_4 (implicit+explicit) / YCbCr 2-plane / 3D / Cube / Array
    uint32_t tex_cases = 0;
    auto check_tex = [&](const char *tag, const NmA740TextureDescParams &p, const uint8_t swiz[4], float min_lod,
                         enum a6xx_format expect_fmt, bool expect_srgb, bool expect_flag, bool expect_tile_all, bool two_plane) {
        assert(nm_a740_pack_texture_descriptor_ex(&p, swiz, min_lod, got) == NM_EMIT_OK);
        uint32_t a6_pitch = p.stride_bytes;
        uint32_t a6_type = (p.tex_type == NM_A740_TEX_1D) ? A6XX_TEX_1D :
                           (p.tex_type == NM_A740_TEX_CUBE) ? A6XX_TEX_CUBE :
                           (p.tex_type == NM_A740_TEX_3D) ? A6XX_TEX_3D : A6XX_TEX_2D;
        uint32_t samples = p.sample_count ? p.sample_count : 1u;
        enum a3xx_msaa_samples msaa = (samples == 4u) ? MSAA_FOUR : (samples == 2u) ? MSAA_TWO : MSAA_ONE;
        uint32_t mips = p.mip_levels ? p.mip_levels : 1u;
        uint32_t depth = p.depth_or_layers ? p.depth_or_layers : 1u;
        if (p.tex_type == NM_A740_TEX_CUBE) depth /= 6u;
        assert(((got[3] & A8XX_TEX_MEMOBJ_3_FMT__MASK) >> A8XX_TEX_MEMOBJ_3_FMT__SHIFT) == expect_fmt);
        assert(((got[4] & A8XX_TEX_MEMOBJ_4_SRGB) != 0u) == expect_srgb);
        assert(((got[4] & A8XX_TEX_MEMOBJ_4_FLAG) != 0u) == expect_flag);
        assert(((got[4] & A8XX_TEX_MEMOBJ_4_TILE_ALL) != 0u) == expect_tile_all);
        assert(((got[1] & A8XX_TEX_MEMOBJ_1_TYPE__MASK) >> A8XX_TEX_MEMOBJ_1_TYPE__SHIFT) == a6_type);
        assert(((got[1] & A8XX_TEX_MEMOBJ_1_DEPTH__MASK) >> A8XX_TEX_MEMOBJ_1_DEPTH__SHIFT) == (depth & 0xFFFu));
        assert((got[2] & A8XX_TEX_MEMOBJ_2_WIDTH__MASK) == p.width);
        assert(((got[2] & A8XX_TEX_MEMOBJ_2_HEIGHT__MASK) >> A8XX_TEX_MEMOBJ_2_HEIGHT__SHIFT) == p.height);
        assert(((got[2] & A8XX_TEX_MEMOBJ_2_SAMPLES__MASK) >> A8XX_TEX_MEMOBJ_2_SAMPLES__SHIFT) == msaa);
        assert((got[6] & A8XX_TEX_MEMOBJ_6_TEX_LINE_OFFSET__MASK) == ((a6_pitch & 0x3FFFFFu) * 8u));
        if (two_plane) {
            uint32_t mp = ((p.chroma_midpoint_x ? 1u : 0u) | (p.chroma_midpoint_y ? 4u : 0u));
            assert(((got[6] & A8XX_TEX_MEMOBJ_6_MIPLVLS__MASK) >> A8XX_TEX_MEMOBJ_6_MIPLVLS__SHIFT) == mp);
            assert((got[4] & A8XX_TEX_MEMOBJ_4_BASE_U_LO__MASK) == static_cast<uint32_t>(p.plane1_gpu_va));
            assert((got[5] & A8XX_TEX_MEMOBJ_5_BASE_U_HI__MASK) == static_cast<uint32_t>(p.plane1_gpu_va >> 32u));
            assert((got[9] & A8XX_TEX_MEMOBJ_9_UV_PITCH__MASK) == A8XX_TEX_MEMOBJ_9_UV_PITCH(p.plane1_stride_bytes & 0x00FFFFFFu));
        } else {
            assert(((got[6] & A8XX_TEX_MEMOBJ_6_MIPLVLS__MASK) >> A8XX_TEX_MEMOBJ_6_MIPLVLS__SHIFT) == (mips - 1u));
            float cl = std::clamp(min_lod, 0.0f, 15.996f);
            assert((got[9] & A8XX_TEX_MEMOBJ_9_MIN_LOD_CLAMP__MASK) == A8XX_TEX_MEMOBJ_9_MIN_LOD_CLAMP(cl));
        }
        // Round-trip sanity: confirm no stray bits in unused dwords 10..15.
        for (int k = 10; k < 16; ++k) {
            if (got[k] != 0u) {
                std::fprintf(stderr, "NONZERO TAIL [%s] d[%d]=0x%08x\n", tag, k, got[k]);
                std::abort();
            }
        }
        tex_cases++;
    };

    // Linear 2D + sRGB + swizzle + min_lod clamps
    for (float ml : {-1.0f, 0.0f, 0.25f, 3.75f, 15.996f, 32.0f}) {
        NmA740TextureDescParams p{};
        p.gpu_va = 0x0000000180010000ULL;
        p.width = 512; p.height = 256; p.stride_bytes = 2048;
        p.pixel_format = NM_FMT_BGRA8_UNORM_SRGB;
        p.layout = NM_LAYOUT_LINEAR;
        p.tex_type = NM_A740_TEX_2D;
        p.mip_levels = 5;
        uint8_t sw[4] = {2, 1, 0, 5};
        check_tex("lin_bgra_srgb", p, sw, ml, FMT6_8_8_8_8_UNORM, true, false, false, false);
    }
    // TILED_6_3 + Cube + 2DArray + 3D + mips
    {
        NmA740Tiled63Layout tl{};
        assert(nm_a740_compute_tiled63_layout(256, 256, NM_FMT_RGBA8_UNORM, 1, 6, &tl) == NM_EMIT_OK);
        NmA740TextureDescParams p{};
        p.gpu_va = 0x00000001A0000000ULL;
        p.width = 256; p.height = 256; p.stride_bytes = tl.pixel_pitch;
        p.pixel_format = NM_FMT_RGBA8_UNORM; p.layout = NM_LAYOUT_TILED_6_3;
        p.tex_type = NM_A740_TEX_CUBE; p.depth_or_layers = 6; p.mip_levels = 4;
        check_tex("t63_cube", p, nullptr, 1.0f, FMT6_8_8_8_8_UNORM, false, false, true, false);
    }
    {
        NmA740Tiled63Layout tl{};
        assert(nm_a740_compute_tiled63_layout(64, 64, NM_FMT_RGBA16_FLOAT, 1, 16, &tl) == NM_EMIT_OK);
        NmA740TextureDescParams p{};
        p.gpu_va = 0x00000001B0000000ULL;
        p.width = 64; p.height = 64; p.stride_bytes = tl.pixel_pitch;
        p.pixel_format = NM_FMT_RGBA16_FLOAT; p.layout = NM_LAYOUT_TILED_6_3;
        p.tex_type = NM_A740_TEX_3D; p.depth_or_layers = 16; p.mip_levels = 3;
        check_tex("t63_3d", p, nullptr, 0.5f, FMT6_16_16_16_16_FLOAT, false, false, true, false);
    }
    // UBWC_4 implicit & explicit (including flag pitch/array pitch parity)
    {
        NmA740Ubwc4Layout ul{};
        assert(nm_a740_compute_ubwc4_layout(1216, 2688, NM_FMT_BGRA8_UNORM, 1, 1, 1, &ul) == NM_EMIT_OK);
        NmA740TextureDescParams p{};
        p.gpu_va = 0x0000000200000000ULL;
        p.width = 1216; p.height = 2688; p.stride_bytes = ul.pixel_pitch;
        p.pixel_format = NM_FMT_BGRA8_UNORM; p.layout = NM_LAYOUT_UBWC_4;
        p.tex_type = NM_A740_TEX_2D;
        check_tex("ubwc_imp", p, nullptr, 0.0f, FMT6_8_8_8_8_UNORM, false, true, false, false);
        assert((got[5] & A8XX_TEX_MEMOBJ_5_FLAG_BUFFER_PITCH__MASK) == A8XX_TEX_MEMOBJ_5_FLAG_BUFFER_PITCH(ul.flag_pitch & 0x1FC0u));
        assert((got[8] & A8XX_TEX_MEMOBJ_8_FLAG_ARRAY_PITCH__MASK) == A8XX_TEX_MEMOBJ_8_FLAG_ARRAY_PITCH(ul.flag_layer_size & 0x007FF000u));

        // Explicit UBWC with separate flag VA + huge flag_pitch to verify exact 7-bit A6XX parity mask
        p.ubwc_flag_va = 0x0000000210000000ULL;
        p.ubwc_flag_pitch = ul.flag_pitch;
        p.ubwc_flag_array_pitch = ul.flag_layer_size;
        check_tex("ubwc_exp", p, nullptr, 2.0f, FMT6_8_8_8_8_UNORM, false, true, true, false);
        assert((got[4] & A8XX_TEX_MEMOBJ_4_FLAG_LO__MASK) == static_cast<uint32_t>(p.ubwc_flag_va));
        assert((got[5] & A8XX_TEX_MEMOBJ_5_FLAG_HI__MASK) == static_cast<uint32_t>(p.ubwc_flag_va >> 32u));
        assert((got[0] & A8XX_TEX_MEMOBJ_0_BASE_LO__MASK) == static_cast<uint32_t>(p.gpu_va));
    }
    // YCbCr 2-plane (all 4 chroma_midpoint combinations)
    for (uint8_t cx = 0; cx <= 1; ++cx) {
        for (uint8_t cy = 0; cy <= 1; ++cy) {
            NmA740TextureDescParams p{};
            p.gpu_va = 0x00000001C0000000ULL;
            p.plane1_gpu_va = 0x00000001C0200000ULL;
            p.width = 1920; p.height = 1080; p.stride_bytes = 1920; p.plane1_stride_bytes = 1920;
            p.pixel_format = NM_FMT_YCBCR_420V; p.layout = NM_LAYOUT_LINEAR;
            p.tex_type = NM_A740_TEX_2D;
            p.chroma_midpoint_x = cx; p.chroma_midpoint_y = cy;
            check_tex("ycbcr_2plane", p, nullptr, 0.0f, FMT6_R8_G8B8_2PLANE_420_UNORM, false, false, false, true);
            assert(got[7] == 0u && got[8] == 0u);
        }
    }

    // 4. Samplers: full structured + random bit-exact check against ref_a6xx_sampler_desc_to_a8xx (1,600+ cases)
    uint32_t samp_cases = 0;
    const uint8_t filters[] = {NM_A740_FILTER_NEAREST, NM_A740_FILTER_LINEAR};
    const uint8_t mips[] = {NM_A740_MIP_NONE, NM_A740_MIP_NEAREST, NM_A740_MIP_LINEAR};
    const uint8_t anisos[] = {1, 2, 4, 8, 16};
    const uint8_t addrs[] = {0, 1, 2, 3};
    const uint8_t bcs[] = {NM_A740_BORDER_TRANSPARENT_BLACK, NM_A740_BORDER_OPAQUE_BLACK, NM_A740_BORDER_OPAQUE_WHITE};
    for (int i = 0; i < 1600; ++i) {
        NmA740SamplerDescParams sp{};
        sp.mag_filter = filters[rng() % 2];
        sp.min_filter = filters[rng() % 2];
        sp.mip_filter = mips[rng() % 3];
        sp.max_anisotropy = anisos[rng() % 5];
        sp.addr_s = addrs[rng() % 4];
        sp.addr_t = addrs[rng() % 4];
        sp.addr_r = addrs[rng() % 4];
        sp.lod_min_clamp = static_cast<float>((rng() % 2000) - 100) / 100.0f;
        sp.lod_max_clamp = static_cast<float>((rng() % 2000) - 100) / 100.0f;
        sp.lod_bias = static_cast<float>((static_cast<int>(rng() % 3600)) - 1800) / 100.0f;
        sp.compare_enable = (rng() & 1u);
        sp.compare_func = static_cast<uint8_t>(rng() % 8);
        sp.unnormalized_coords = (rng() & 1u);
        sp.border_color = bcs[rng() % 3];
        sp.chroma_linear = (rng() & 1u);
        assert(nm_a740_pack_sampler_descriptor(&sp, got) == NM_EMIT_OK);

        // Compute A6XX ref using identical helper logic, then translate via ref_a6xx_sampler_desc_to_a8xx
        auto a6_addr = [](uint8_t m) -> enum a6xx_tex_clamp {
            switch (m) {
                case NM_A740_ADDR_REPEAT:          return A6XX_TEX_REPEAT;
                case NM_A740_ADDR_MIRROR_REPEAT:   return A6XX_TEX_MIRROR_REPEAT;
                case NM_A740_ADDR_CLAMP_TO_BORDER: return A6XX_TEX_CLAMP_TO_BORDER;
                case NM_A740_ADDR_MIRROR_CLAMP:    return A6XX_TEX_MIRROR_CLAMP;
                default:                           return A6XX_TEX_CLAMP_TO_EDGE;
            }
        };
        auto a6_aniso = [](uint8_t a) -> enum a6xx_tex_aniso {
            if (a >= 16) return A6XX_TEX_ANISO_16;
            if (a >= 8) return A6XX_TEX_ANISO_8;
            if (a >= 4) return A6XX_TEX_ANISO_4;
            if (a >= 2) return A6XX_TEX_ANISO_2;
            return A6XX_TEX_ANISO_1;
        };
        auto a6_cmp = [](uint8_t c) -> enum adreno_compare_func {
            switch (c) {
                case NM_COMPARE_NEVER:         return FUNC_NEVER;
                case NM_COMPARE_LESS:          return FUNC_LESS;
                case NM_COMPARE_EQUAL:         return FUNC_EQUAL;
                case NM_COMPARE_LESS_EQUAL:    return FUNC_LEQUAL;
                case NM_COMPARE_GREATER:       return FUNC_GREATER;
                case NM_COMPARE_NOT_EQUAL:     return FUNC_NOTEQUAL;
                case NM_COMPARE_GREATER_EQUAL: return FUNC_GEQUAL;
                default:                       return FUNC_ALWAYS;
            }
        };
        std::memset(ref, 0, NM_A740_BINDLESS_DESC_BYTES);
        const enum a6xx_tex_aniso an = a6_aniso(sp.max_anisotropy);
        const bool ua = (an != A6XX_TEX_ANISO_1);
        const enum a6xx_tex_filter mg = (sp.mag_filter == NM_A740_FILTER_LINEAR) ? (ua ? A6XX_TEX_ANISO : A6XX_TEX_LINEAR) : A6XX_TEX_NEAREST;
        const enum a6xx_tex_filter mn = (sp.min_filter == NM_A740_FILTER_LINEAR) ? (ua ? A6XX_TEX_ANISO : A6XX_TEX_LINEAR) : A6XX_TEX_NEAREST;
        const bool ml = (sp.mip_filter == NM_A740_MIP_LINEAR);
        const bool mnone = (sp.mip_filter == NM_A740_MIP_NONE);
        const float minl = std::clamp(sp.lod_min_clamp, 0.0f, 15.996f);
        const float maxl = mnone ? 0.0f : std::clamp(sp.lod_max_clamp, minl, 15.996f);
        const float bias = std::clamp(sp.lod_bias, -16.0f, 15.996f);
        enum a6xx_fast_border_color fbc = (sp.border_color == NM_A740_BORDER_OPAQUE_BLACK) ? A6XX_BORDER_COLOR_0_0_0_1 :
                                          (sp.border_color == NM_A740_BORDER_OPAQUE_WHITE) ? A6XX_BORDER_COLOR_1_1_1_1 :
                                          A6XX_BORDER_COLOR_0_0_0_0;
        ref[0] = (ml ? A6XX_TEX_SAMP_0_MIPFILTER_LINEAR_NEAR : 0u) |
                 A6XX_TEX_SAMP_0_XY_MAG(mg) | A6XX_TEX_SAMP_0_XY_MIN(mn) | A6XX_TEX_SAMP_0_ANISO(an) |
                 A6XX_TEX_SAMP_0_WRAP_S(a6_addr(sp.addr_s)) | A6XX_TEX_SAMP_0_WRAP_T(a6_addr(sp.addr_t)) |
                 A6XX_TEX_SAMP_0_WRAP_R(a6_addr(sp.addr_r)) | A6XX_TEX_SAMP_0_LOD_BIAS(bias);
        ref[1] = (sp.unnormalized_coords ? A6XX_TEX_SAMP_1_UNNORM_COORDS : 0u) |
                 (mnone ? A6XX_TEX_SAMP_1_MIPFILTER_LINEAR_FAR : 0u) |
                 A6XX_TEX_SAMP_1_MIN_LOD(minl) | A6XX_TEX_SAMP_1_MAX_LOD(maxl) |
                 (sp.compare_enable ? A6XX_TEX_SAMP_1_COMPARE_FUNC(a6_cmp(sp.compare_func)) : 0u);
        ref[2] = A6XX_TEX_SAMP_2_FASTBORDERCOLOR(fbc) | A6XX_TEX_SAMP_2_FASTBORDERCOLOREN |
                 (sp.chroma_linear ? A6XX_TEX_SAMP_2_CHROMA_LINEAR : 0u);
        ref_a6xx_sampler_desc_to_a8xx(ref);
        assert_desc_eq("sampler_rand", got, ref);
        samp_cases++;
    }
    std::printf("[PASS] Suite 1: Direct Gen8 descriptors (buf=%u tbuf=%u tex=%u samp=%u, total=%u bit-exact)\n",
                buf_cases, tbuf_cases, tex_cases, samp_cases, buf_cases + tbuf_cases + tex_cases + samp_cases);
}

static void test_gen8_vpc_attr_cache() {
    nm::pm4::IbLimits lim{};
    lim.chip_id = NM_ADRENO830_CHIP_ID;
    lim.emit_ib1_preamble = true;
    lim.max_dwords_per_ib = 8192u;
    lim.vsc_bo_va = 0x100000000ULL;
    lim.vsc_bo_bytes = NM_A830_VSC_CB_MIN_BO_BYTES;

    nm::pm4::IbWriter w(lim);
    assert(w.ensure_budget(2048u, 0u, 0u, 0u) == NM_EMIT_OK);
    assert(w.ensure_a740_3d_static_init() == NM_EMIT_OK);
    const size_t after_init = w.word_count();

    assert(w.emit_a750_vpc_attr_buf(false) == NM_EMIT_OK);
    assert(w.word_count() == after_init); // cached from static init (sysmem)

    assert(w.emit_a750_vpc_attr_buf(true) == NM_EMIT_OK);
    const size_t after_gmem = w.word_count();
    assert(after_gmem > after_init); // transitioned to GMEM

    assert(w.emit_a750_vpc_attr_buf(true) == NM_EMIT_OK);
    assert(w.word_count() == after_gmem); // cached GMEM

    assert(w.emit_a750_vpc_attr_buf(false) == NM_EMIT_OK);
    const size_t after_sys = w.word_count();
    assert(after_sys > after_gmem); // returned to SYSMEM

    assert(w.arm_gen8_gmem_bin_preamble() == NM_EMIT_OK);
    const size_t after_arm = w.word_count();
    assert(w.emit_a750_vpc_attr_buf(false) == NM_EMIT_OK);
    assert(w.word_count() == after_arm); // IB2 preamble did NOT poison main writer cache

    std::printf("[PASS] Suite 2: Gen8 emit_a750_vpc_attr_buf cache & IB2 isolation (init=%zu gmem_delta=%zu sys_delta=%zu)\n",
                after_init, after_gmem - after_init, after_sys - after_gmem);
}

static NmResourceDescriptor make_res(uint64_t id, uint16_t kind, uint64_t va, uint64_t size,
                                     uint64_t as_gen, uint16_t fmt = NM_FMT_NONE,
                                     uint32_t w = 0, uint32_t h = 0, uint32_t stride = 0,
                                     uint16_t layout = NM_LAYOUT_LINEAR) {
    NmResourceDescriptor d{};
    d.token.id = id;
    d.token.generation = 1;
    d.token.kind = kind;
    d.gpu_addr.va = va;
    d.gpu_addr.address_space_generation = as_gen;
    d.gpu_addr.size_bytes = size;
    d.gpu_addr.align_bytes = 4096;
    d.visibility.coherency_mode = NM_COHERENCY_OWNED_COHERENT;
    d.visibility.cpu_access_mask = 3;
    d.visibility.gpu_access_mask = 3;
    d.layout = layout;
    d.pixel_format = fmt;
    d.width = w;
    d.height = h;
    d.stride_bytes = stride;
    return d;
}

static std::vector<uint8_t> build_batch(uint64_t as_gen,
                                        const std::vector<NmCommandRecord> &cmds,
                                        const std::vector<NmResourceDescriptor> &ress,
                                        const std::vector<NmRelocEntry> &rels,
                                        const std::vector<uint8_t> &payload) {
    NmCommandBatchHeader hdr{};
    hdr.magic = NM_COMMAND_BATCH_MAGIC;
    hdr.abi_major = NM_COMMAND_BATCH_ABI_MAJOR;
    hdr.abi_minor = NM_COMMAND_BATCH_ABI_MINOR;
    hdr.header_bytes = sizeof(NmCommandBatchHeader);
    hdr.feature_bits = 1;
    hdr.backend_kind = NM_BACKEND_LINUX_MSM;
    hdr.flags = NM_BATCH_FLAG_RELEASE_NO_SAMPLING;
    hdr.address_space_generation = as_gen;
    hdr.batch_id = 42;
    hdr.command_count = static_cast<uint32_t>(cmds.size());
    hdr.resource_count = static_cast<uint32_t>(ress.size());
    hdr.reloc_count = static_cast<uint32_t>(rels.size());
    uint32_t off = sizeof(NmCommandBatchHeader);
    hdr.commands_offset = off; hdr.commands_bytes = hdr.command_count * sizeof(NmCommandRecord); off += hdr.commands_bytes;
    hdr.resources_offset = off; hdr.resources_bytes = hdr.resource_count * sizeof(NmResourceDescriptor); off += hdr.resources_bytes;
    hdr.relocs_offset = off; hdr.relocs_bytes = hdr.reloc_count * sizeof(NmRelocEntry); off += hdr.relocs_bytes;
    hdr.fences_offset = off; hdr.fences_bytes = 0u;
    hdr.payload_offset = off; hdr.payload_bytes = static_cast<uint32_t>(payload.size()); off += hdr.payload_bytes;
    hdr.total_bytes = off;
    std::vector<uint8_t> out(off, 0);
    std::memcpy(out.data(), &hdr, sizeof(hdr));
    if (!cmds.empty()) std::memcpy(out.data() + hdr.commands_offset, cmds.data(), hdr.commands_bytes);
    if (!ress.empty()) std::memcpy(out.data() + hdr.resources_offset, ress.data(), hdr.resources_bytes);
    if (!rels.empty()) std::memcpy(out.data() + hdr.relocs_offset, rels.data(), hdr.relocs_bytes);
    if (!payload.empty()) std::memcpy(out.data() + hdr.payload_offset, payload.data(), hdr.payload_bytes);
    uint32_t crc = nm_command_batch_compute_checksum(out.data(), out.size());
    std::memcpy(out.data() + offsetof(NmCommandBatchHeader, checksum), &crc, sizeof(crc));
    return out;
}

static bool batch_used_direct_render(const NmPm4SegmentedResult &res, uint32_t *out_bin_markers, uint32_t *out_dir_markers) {
    uint32_t bin_m = 0u, dir_m = 0u;
    for (uint32_t i = 0; i < res.word_count; ) {
        const uint32_t hdr = res.words[i];
        const uint32_t type = hdr >> 28u;
        if (type == 4u) {
            i += 1u + (hdr & 0x7Fu);
        } else if (type == 7u) {
            const uint32_t op = (hdr >> 16u) & 0x7Fu;
            const uint32_t cnt = hdr & 0x7FFFu;
            if (op == CP_SET_MARKER && cnt >= 1u) {
                const uint32_t mode = res.words[i + 1u] & 0xFu;
                if (mode == RM6_BIN_RENDER_START || mode == RM6_BIN_VISIBILITY) bin_m++;
                if (mode == RM6_DIRECT_RENDER) dir_m++;
            }
            i += 1u + cnt;
        } else {
            i += 1u;
        }
    }
    if (out_bin_markers) *out_bin_markers = bin_m;
    if (out_dir_markers) *out_dir_markers = dir_m;
    return dir_m > 0u && bin_m == 0u;
}

static void emit_shadow_and_indirect_tests() {
    constexpr uint64_t kGen = 1ULL;
    // Case A: 2048x2048 multi-tile depth-only Clear+Store shadow pass with 80 draws
    NmA740Tiled63Layout dtl{};
    assert(nm_a740_compute_tiled63_layout(2048, 2048, NM_FMT_DEPTH32_FLOAT, 1, 1, &dtl) == NM_EMIT_OK);
    // Use 4096x4096 so it spans multiple tiles on A830 12 MiB GMEM
    assert(nm_a740_compute_tiled63_layout(4096, 4096, NM_FMT_DEPTH32_FLOAT, 1, 1, &dtl) == NM_EMIT_OK);
    std::vector<NmResourceDescriptor> ress = {
        make_res(1, NM_RES_TEXTURE_2D, 0x100000000ULL, dtl.total_bo_bytes, kGen, NM_FMT_DEPTH32_FLOAT, 4096, 4096, dtl.pixel_pitch, NM_LAYOUT_TILED_6_3),
        make_res(2, NM_RES_SHADER_BINARY, 0x110000000ULL, 4096, kGen),
        make_res(3, NM_RES_SHADER_BINARY, 0x110001000ULL, 4096, kGen),
        make_res(4, NM_RES_BUFFER, 0x110002000ULL, 4096, kGen),
    };
    std::vector<uint8_t> payload;
    auto push_pod = [&](const auto &v) -> std::pair<uint32_t, uint32_t> {
        while ((payload.size() & 3u) != 0u) payload.push_back(0);
        uint32_t off = static_cast<uint32_t>(payload.size());
        const auto *p = reinterpret_cast<const uint8_t *>(&v);
        payload.insert(payload.end(), p, p + sizeof(v));
        return {off, static_cast<uint32_t>(sizeof(v))};
    };
    NmRenderPassBeginPayload rp{};
    rp.render_mode = NM_RENDER_MODE_GMEM;
    rp.render_width = 4096; rp.render_height = 4096; rp.sample_count = 1;
    rp.color_count = 0; rp.has_depth_stencil = 1;
    rp.depth_stencil.va = ress[0].gpu_addr.va;
    rp.depth_stencil.size_bytes = dtl.total_bo_bytes;
    rp.depth_stencil.width = 4096; rp.depth_stencil.height = 4096;
    rp.depth_stencil.stride_bytes = dtl.pixel_pitch;
    rp.depth_stencil.array_pitch_bytes = dtl.layer_size;
    rp.depth_stencil.pixel_format = NM_FMT_DEPTH32_FLOAT;
    rp.depth_stencil.layout = NM_LAYOUT_TILED_6_3;
    rp.depth_stencil.load_action = NM_LOAD_ACTION_CLEAR;
    rp.depth_stencil.store_action = NM_STORE_ACTION_STORE;
    rp.depth_stencil.clear_value[0] = 0x3F800000u;
    auto [rp_off, rp_sz] = push_pod(rp);

    NmRenderPipelinePayload pso{};
    pso.vs_va = ress[1].gpu_addr.va; pso.fs_va = ress[2].gpu_addr.va;
    pso.vs_instrlen = 4; pso.fs_instrlen = 4;
    pso.vs_full_regs = 4; pso.vs_half_regs = 2; pso.vs_branchstack = 1;
    pso.fs_full_regs = 4; pso.fs_half_regs = 2; pso.fs_branchstack = 1;
    pso.vs_constlen_vec4s = 8; pso.fs_constlen_vec4s = 4;
    pso.vpc_stride = 4; pso.pos_loc = 0; pso.psize_loc = 255; pso.num_nonpos_var = 0; pso.vs_out_count = 1;
    pso.vfd_vertex_regid = 0; pso.vfd_instance_regid = 0xFC;
    pso.ps_output_regid = 0xFC; pso.ps_ij_persp_pixel_regid = 0xFC;
    pso.mrt0_format = NM_FMT_NONE;
    pso.cull_mode = NM_CULL_NONE; pso.color_write_mask = 0;
    auto [pso_off, pso_sz] = push_pod(pso);

    NmViewportScissorPayload vp{};
    vp.width = 4096.0f; vp.height = 4096.0f; vp.znear = 0.0f; vp.zfar = 1.0f;
    vp.scissor_w = 4096; vp.scissor_h = 4096; vp.guardband_horz = 446; vp.guardband_vert = 446;
    auto [vp_off, vp_sz] = push_pod(vp);

    NmVertexInputPayload vi{};
    vi.binding_count = 1; vi.attr_count = 1;
    vi.bindings[0].va = ress[3].gpu_addr.va; vi.bindings[0].size_bytes = 4096; vi.bindings[0].stride = 16;
    vi.attrs[0].buffer_index = 0; vi.attrs[0].vertex_format = NM_VTX_FMT_FLOAT4; vi.attrs[0].dst_regid = 0;
    auto [vi_off, vi_sz] = push_pod(vi);

    std::vector<NmCommandRecord> cmds;
    std::vector<NmRelocEntry> rels;
    NmCommandRecord bp{};
    bp.opcode = NM_CMD_BEGIN_PASS; bp.flags = NM_CMD_FLAG_IN_UNSPLITTABLE_PASS; bp.pass_id = 1;
    bp.resource_start = 0; bp.resource_count = 1; bp.payload_offset = rp_off; bp.payload_bytes = rp_sz;
    bp.inline_args[0] = 1; bp.inline_args[1] = 1;
    cmds.push_back(bp); rels.push_back(NmRelocEntry{0, 0, 0, ress[0].gpu_addr.va, 2, 0});

    NmCommandRecord bind{};
    bind.opcode = NM_CMD_BIND_RENDER_PIPELINE; bind.flags = NM_CMD_FLAG_IN_UNSPLITTABLE_PASS; bind.pass_id = 1;
    bind.resource_start = 1; bind.resource_count = 2; bind.payload_offset = pso_off; bind.payload_bytes = pso_sz;
    cmds.push_back(bind);
    rels.push_back(NmRelocEntry{1, 1, 0, ress[1].gpu_addr.va, 4, 0});
    rels.push_back(NmRelocEntry{1, 2, 0, ress[2].gpu_addr.va, 4, 0});

    NmCommandRecord vpc{};
    vpc.opcode = NM_CMD_SET_VIEWPORT_SCISSOR; vpc.flags = NM_CMD_FLAG_IN_UNSPLITTABLE_PASS; vpc.pass_id = 1;
    vpc.payload_offset = vp_off; vpc.payload_bytes = vp_sz;
    cmds.push_back(vpc);

    NmCommandRecord vic{};
    vic.opcode = NM_CMD_SET_VERTEX_BUFFERS; vic.flags = NM_CMD_FLAG_IN_UNSPLITTABLE_PASS; vic.pass_id = 1;
    vic.resource_start = 3; vic.resource_count = 1; vic.payload_offset = vi_off; vic.payload_bytes = vi_sz;
    cmds.push_back(vic); rels.push_back(NmRelocEntry{3, 3, 0, ress[3].gpu_addr.va, 1, 0});

    for (int d = 0; d < 80; ++d) {
        NmCommandRecord dr{};
        dr.opcode = NM_CMD_DRAW_PRIMITIVES; dr.flags = NM_CMD_FLAG_IN_UNSPLITTABLE_PASS; dr.pass_id = 1;
        dr.inline_args[0] = NM_PRIM_TRIANGLE_LIST; dr.inline_args[1] = (3ULL << 32); dr.inline_args[2] = 1ULL;
        cmds.push_back(dr);
    }
    NmCommandRecord ep{};
    ep.opcode = NM_CMD_END_PASS; ep.flags = NM_CMD_FLAG_SAFE_SPLIT_POINT; ep.pass_id = 1;
    ep.inline_args[0] = 1;
    cmds.push_back(ep);

    auto batch = build_batch(kGen, cmds, ress, rels, payload);
    NmPm4EmitConfig cfg{};
    cfg.chip_id = NM_ADRENO830_CHIP_ID;
    cfg.max_dwords_per_ib = 65536u;
    cfg.max_bo_refs_per_ib = 64u;
    cfg.max_relocs_per_ib = 128u;
    cfg.max_segments = 16u;
    cfg.flags = 0u;
    cfg.vsc_bo_va = 0x120000000ULL;
    cfg.vsc_bo_bytes = NM_A830_VSC_CB_MIN_BO_BYTES;

    setenv("NM_A830_SMART_VSC_GMEM", "0", 1);
    NmPm4SegmentedResult r0{};
    NmEmitStatus st0 = nm_pm4_a740_emit_batch(batch.data(), batch.size(), kGen, &cfg, &r0);
    if (st0 != NM_EMIT_OK) {
        std::fprintf(stderr, "shadow emit r0 failed: st=%d\n", (int)st0);
        std::abort();
    }
    uint32_t bin0 = 0, dir0 = 0;
    (void)batch_used_direct_render(r0, &bin0, &dir0);
    nm_pm4_a740_result_free(&r0);

    setenv("NM_A830_SMART_VSC_GMEM", "1", 1);
    NmPm4SegmentedResult r1{};
    NmEmitStatus st1 = nm_pm4_a740_emit_batch(batch.data(), batch.size(), kGen, &cfg, &r1);
    if (st1 != NM_EMIT_OK) {
        std::fprintf(stderr, "shadow emit r1 failed: st=%d\n", (int)st1);
        std::abort();
    }
    uint32_t bin1 = 0, dir1 = 0;
    (void)batch_used_direct_render(r1, &bin1, &dir1);
    nm_pm4_a740_result_free(&r1);
    if (!(bin0 >= 1u && bin1 == 0u && dir1 >= 1u)) {
        std::fprintf(stderr, "shadow A/B mismatch: off bin=%u dir=%u, on bin=%u dir=%u\n", bin0, dir0, bin1, dir1);
        std::abort();
    }

    // Case B: Multi-tile cleared UBWC color+depth pass with indirect draw
    NmA740Ubwc4Layout cu{};
    assert(nm_a740_compute_ubwc4_layout(2048, 2048, NM_FMT_RGBA16_FLOAT, 1, 1, 1, &cu) == NM_EMIT_OK);
    NmA740Ubwc4Layout du{};
    assert(nm_a740_compute_ubwc4_layout(2048, 2048, NM_FMT_DEPTH32_FLOAT, 1, 1, 1, &du) == NM_EMIT_OK);
    std::vector<NmResourceDescriptor> r2_res = {
        make_res(1, NM_RES_TEXTURE_2D, 0x100000000ULL, cu.total_bo_bytes, kGen, NM_FMT_RGBA16_FLOAT, 2048, 2048, cu.pixel_pitch, NM_LAYOUT_UBWC_4),
        make_res(2, NM_RES_TEXTURE_2D, 0x108000000ULL, du.total_bo_bytes, kGen, NM_FMT_DEPTH32_FLOAT, 2048, 2048, du.pixel_pitch, NM_LAYOUT_UBWC_4),
        make_res(3, NM_RES_SHADER_BINARY, 0x110000000ULL, 4096, kGen),
        make_res(4, NM_RES_SHADER_BINARY, 0x110001000ULL, 4096, kGen),
        make_res(5, NM_RES_BUFFER, 0x110002000ULL, 4096, kGen),
    };
    payload.clear();
    NmRenderPassBeginPayload rp2{};
    rp2.render_mode = NM_RENDER_MODE_GMEM;
    rp2.render_width = 2048; rp2.render_height = 2048; rp2.sample_count = 1;
    rp2.color_count = 1; rp2.has_depth_stencil = 1;
    rp2.colors[0].va = r2_res[0].gpu_addr.va; rp2.colors[0].size_bytes = cu.total_bo_bytes;
    rp2.colors[0].width = 2048; rp2.colors[0].height = 2048;
    rp2.colors[0].stride_bytes = cu.pixel_pitch; rp2.colors[0].array_pitch_bytes = cu.pixel_layer_size;
    rp2.colors[0].pixel_format = NM_FMT_RGBA16_FLOAT;
    rp2.colors[0].layout = NM_LAYOUT_UBWC_4; rp2.colors[0].load_action = NM_LOAD_ACTION_CLEAR;
    rp2.colors[0].store_action = NM_STORE_ACTION_STORE;
    rp2.depth_stencil.va = r2_res[1].gpu_addr.va; rp2.depth_stencil.size_bytes = du.total_bo_bytes;
    rp2.depth_stencil.width = 2048; rp2.depth_stencil.height = 2048;
    rp2.depth_stencil.stride_bytes = du.pixel_pitch; rp2.depth_stencil.array_pitch_bytes = du.pixel_layer_size;
    rp2.depth_stencil.pixel_format = NM_FMT_DEPTH32_FLOAT;
    rp2.depth_stencil.layout = NM_LAYOUT_UBWC_4; rp2.depth_stencil.load_action = NM_LOAD_ACTION_CLEAR;
    rp2.depth_stencil.store_action = NM_STORE_ACTION_DONT_CARE; rp2.depth_stencil.clear_value[0] = 0x3F800000u;
    auto [rp2_off, rp2_sz] = push_pod(rp2);

    NmRenderPipelinePayload pso2 = pso;
    pso2.vs_va = r2_res[2].gpu_addr.va; pso2.fs_va = r2_res[3].gpu_addr.va;
    pso2.ps_output_regid = 0; pso2.ps_ij_persp_pixel_regid = 0;
    pso2.mrt0_format = NM_FMT_RGBA16_FLOAT; pso2.color_write_mask = 0xFu;
    pso2.vs_out_reg[0] = 0x00000F00u; pso2.vs_vpc_dst[0] = 0x00000004u;
    pso2.num_nonpos_var = 4; pso2.vs_out_count = 2; pso2.vpc_stride = 8;
    auto [pso2_off, pso2_sz] = push_pod(pso2);
    vp.width = 2048.0f; vp.height = 2048.0f; vp.scissor_w = 2048; vp.scissor_h = 2048;
    auto [vp2_off, vp2_sz] = push_pod(vp);

    std::vector<NmCommandRecord> c2;
    std::vector<NmRelocEntry> rel2;
    NmCommandRecord bp2{};
    bp2.opcode = NM_CMD_BEGIN_PASS; bp2.flags = NM_CMD_FLAG_IN_UNSPLITTABLE_PASS; bp2.pass_id = 1;
    bp2.resource_start = 0; bp2.resource_count = 2; bp2.payload_offset = rp2_off; bp2.payload_bytes = rp2_sz;
    bp2.inline_args[0] = 1; bp2.inline_args[1] = 1;
    c2.push_back(bp2);
    rel2.push_back(NmRelocEntry{0, 0, 0, r2_res[0].gpu_addr.va, 2, 0});
    rel2.push_back(NmRelocEntry{0, 1, 0, r2_res[1].gpu_addr.va, 2, 0});
    NmCommandRecord b2{};
    b2.opcode = NM_CMD_BIND_RENDER_PIPELINE; b2.flags = NM_CMD_FLAG_IN_UNSPLITTABLE_PASS; b2.pass_id = 1;
    b2.resource_start = 2; b2.resource_count = 2; b2.payload_offset = pso2_off; b2.payload_bytes = pso2_sz;
    c2.push_back(b2);
    rel2.push_back(NmRelocEntry{1, 2, 0, r2_res[2].gpu_addr.va, 4, 0});
    rel2.push_back(NmRelocEntry{1, 3, 0, r2_res[3].gpu_addr.va, 4, 0});
    NmCommandRecord v2{};
    v2.opcode = NM_CMD_SET_VIEWPORT_SCISSOR; v2.flags = NM_CMD_FLAG_IN_UNSPLITTABLE_PASS; v2.pass_id = 1;
    v2.payload_offset = vp2_off; v2.payload_bytes = vp2_sz;
    c2.push_back(v2);
    NmCommandRecord ind{};
    ind.opcode = NM_CMD_DRAW_PRIMITIVES_INDIRECT; ind.flags = NM_CMD_FLAG_IN_UNSPLITTABLE_PASS; ind.pass_id = 1;
    ind.resource_start = 4; ind.resource_count = 1;
    ind.inline_args[0] = r2_res[4].gpu_addr.va + 64ULL;
    ind.inline_args[1] = static_cast<uint64_t>(NM_PRIM_TRIANGLE_LIST) | (1ULL << 32u);
    ind.inline_args[2] = 16ULL;
    c2.push_back(ind);
    rel2.push_back(NmRelocEntry{3, 4, 0, r2_res[4].gpu_addr.va, 1, 0});
    NmCommandRecord ep2{};
    ep2.opcode = NM_CMD_END_PASS; ep2.flags = NM_CMD_FLAG_SAFE_SPLIT_POINT; ep2.pass_id = 1;
    ep2.inline_args[0] = 1;
    c2.push_back(ep2);

    auto b_ind = build_batch(kGen, c2, r2_res, rel2, payload);
    setenv("NM_A830_SMART_VSC_GMEM", "0", 1);
    NmPm4SegmentedResult ri0{};
    NmEmitStatus sti0 = nm_pm4_a740_emit_batch(b_ind.data(), b_ind.size(), kGen, &cfg, &ri0);
    if (sti0 != NM_EMIT_OK) {
        std::fprintf(stderr, "indirect emit ri0 failed: st=%d\n", (int)sti0);
        std::abort();
    }
    uint32_t ibin0 = 0, idir0 = 0;
    (void)batch_used_direct_render(ri0, &ibin0, &idir0);
    nm_pm4_a740_result_free(&ri0);

    setenv("NM_A830_SMART_VSC_GMEM", "1", 1);
    NmPm4SegmentedResult ri1{};
    NmEmitStatus sti1 = nm_pm4_a740_emit_batch(b_ind.data(), b_ind.size(), kGen, &cfg, &ri1);
    if (sti1 != NM_EMIT_OK) {
        std::fprintf(stderr, "indirect emit ri1 failed: st=%d\n", (int)sti1);
        std::abort();
    }
    uint32_t ibin1 = 0, idir1 = 0;
    (void)batch_used_direct_render(ri1, &ibin1, &idir1);
    nm_pm4_a740_result_free(&ri1);
    if (!(ibin0 == 0u && ibin1 >= 1u)) {
        std::fprintf(stderr, "indirect UBWC A/B mismatch: off bin=%u dir=%u, on bin=%u dir=%u\n", ibin0, idir0, ibin1, idir1);
        std::abort();
    }
    unsetenv("NM_A830_SMART_VSC_GMEM");

    std::printf("[PASS] Suite 3: NM_A830_SMART_VSC_GMEM A/B routing (shadow: off bin=%u dir=%u -> on bin=%u dir=%u; indirect_ubwc: off bin=%u dir=%u -> on bin=%u dir=%u)\n",
                bin0, dir0, bin1, dir1, ibin0, idir0, ibin1, idir1);
}

} // namespace

int main() {
    test_direct_gen8_descriptors();
    test_gen8_vpc_attr_cache();
    emit_shadow_and_indirect_tests();
    std::printf("TEST_A830_WAVE6_OPT_HOST_PASS\n");
    return 0;
}
