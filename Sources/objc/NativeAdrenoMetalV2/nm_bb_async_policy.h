// SPDX-License-Identifier: BSD-2-Clause-Patent
// Pure C++17 state machine for iOS backboardd asynchronous command-buffer offload.
// Zero Objective-C / Metal / IOKit dependencies so it can be host-tested with ASan+UBSan.
#pragma once

#include <stdint.h>

static constexpr uint8_t kNmBbAsyncWarmCap = 16u;
static constexpr uint8_t kNmBbAsyncMultiOrUnknown = 3u;

struct NmV2BbAsyncTracker {
    uint32_t warmedSurfIds[kNmBbAsyncWarmCap];
    uint8_t warmedCount;
    uint32_t lastAsyncSurfId;
};

enum NmV2BbAsyncReason : uint8_t {
    kNmBbAsyncOffscreen = 0,
    kNmBbAsyncExtSurface = 1,
    kNmBbAsyncSkipDisabled = 2,
    kNmBbAsyncSkipBlocker = 3,
    kNmBbAsyncSkipEventSignal = 4,
    kNmBbAsyncSkipQDepth = 5,
    kNmBbAsyncSkipMultiOrUnknownSurf = 6,
    kNmBbAsyncSkipColdSurf = 7,
    kNmBbAsyncSkipSameSurf = 8,
};

static inline void nm_v2_bb_async_tracker_init(NmV2BbAsyncTracker *tr) {
    if (!tr) return;
    for (uint8_t i = 0u; i < kNmBbAsyncWarmCap; ++i) {
        tr->warmedSurfIds[i] = 0u;
    }
    tr->warmedCount = 0u;
    tr->lastAsyncSurfId = 0u;
}

static inline void nm_v2_bb_async_record_ext_surf_id(uint32_t ids[2], uint8_t *count, uint32_t surfId) {
    if (!ids || !count) return;
    if (*count >= kNmBbAsyncMultiOrUnknown) return;
    if (surfId == 0u) {
        *count = kNmBbAsyncMultiOrUnknown;
        return;
    }
    if (*count == 0u) {
        ids[0] = surfId;
        *count = 1u;
        return;
    }
    if (ids[0] == surfId) return;
    if (*count == 1u) {
        ids[1] = surfId;
        *count = 2u;
        return;
    }
    if (ids[1] == surfId) return;
    *count = kNmBbAsyncMultiOrUnknown;
}

static inline bool nm_v2_bb_async_is_warmed(const NmV2BbAsyncTracker *tr, uint32_t surfId) {
    if (!tr || surfId == 0u) return false;
    const uint8_t n = (tr->warmedCount <= kNmBbAsyncWarmCap) ? tr->warmedCount : kNmBbAsyncWarmCap;
    for (uint8_t i = 0u; i < n; ++i) {
        if (tr->warmedSurfIds[i] == surfId) return true;
    }
    return false;
}

static inline void nm_v2_bb_async_bump_mru(NmV2BbAsyncTracker *tr, uint32_t surfId) {
    if (!tr || surfId == 0u) return;
    uint8_t n = (tr->warmedCount <= kNmBbAsyncWarmCap) ? tr->warmedCount : kNmBbAsyncWarmCap;
    uint8_t found = kNmBbAsyncWarmCap;
    for (uint8_t i = 0u; i < n; ++i) {
        if (tr->warmedSurfIds[i] == surfId) {
            found = i;
            break;
        }
    }
    if (found < n) {
        for (uint8_t i = found; i > 0u; --i) {
            tr->warmedSurfIds[i] = tr->warmedSurfIds[i - 1u];
        }
        tr->warmedSurfIds[0] = surfId;
        return;
    }
    const uint8_t limit = (n < kNmBbAsyncWarmCap) ? n : (uint8_t)(kNmBbAsyncWarmCap - 1u);
    for (uint8_t i = limit; i > 0u; --i) {
        tr->warmedSurfIds[i] = tr->warmedSurfIds[i - 1u];
    }
    tr->warmedSurfIds[0] = surfId;
    if (n < kNmBbAsyncWarmCap) {
        tr->warmedCount = (uint8_t)(n + 1u);
    } else {
        tr->warmedCount = kNmBbAsyncWarmCap;
    }
}

static inline NmV2BbAsyncReason nm_v2_bb_async_decide(const NmV2BbAsyncTracker *tr,
                                                      bool offscreenEnabled,
                                                      bool extSurfaceEnabled,
                                                      bool hasExtIosWrite,
                                                      uint8_t writeIdCount,
                                                      uint32_t writeSurfId,
                                                      bool hasPendingEventSignals,
                                                      uint32_t pendingSubmissions,
                                                      bool hasOtherBlockers) {
    if (!offscreenEnabled && !extSurfaceEnabled) return kNmBbAsyncSkipDisabled;
    if (hasOtherBlockers) return kNmBbAsyncSkipBlocker;
    if (hasPendingEventSignals) return kNmBbAsyncSkipEventSignal;
    if (!hasExtIosWrite) {
        if (!offscreenEnabled) return kNmBbAsyncSkipDisabled;
        return (pendingSubmissions <= 2u) ? kNmBbAsyncOffscreen : kNmBbAsyncSkipQDepth;
    }
    if (!extSurfaceEnabled) return kNmBbAsyncSkipDisabled;
    if (writeIdCount != 1u || writeSurfId == 0u) return kNmBbAsyncSkipMultiOrUnknownSurf;
    if (pendingSubmissions > 1u) return kNmBbAsyncSkipQDepth;
    if (!nm_v2_bb_async_is_warmed(tr, writeSurfId)) return kNmBbAsyncSkipColdSurf;
    if (tr && writeSurfId == tr->lastAsyncSurfId) return kNmBbAsyncSkipSameSurf;
    return kNmBbAsyncExtSurface;
}

static inline bool nm_v2_bb_async_reason_allowed(NmV2BbAsyncReason r) {
    return (r == kNmBbAsyncOffscreen || r == kNmBbAsyncExtSurface);
}

static inline void nm_v2_bb_async_on_commit(NmV2BbAsyncTracker *tr,
                                            bool ranAsync,
                                            bool hasExtIosWrite,
                                            uint8_t writeIdCount,
                                            uint32_t writeSurfId) {
    if (!tr) return;
    if (ranAsync) {
        if (hasExtIosWrite && writeIdCount == 1u && writeSurfId != 0u) {
            tr->lastAsyncSurfId = writeSurfId;
            nm_v2_bb_async_bump_mru(tr, writeSurfId);
        }
        return;
    }
    tr->lastAsyncSurfId = 0u;
    if (hasExtIosWrite && writeIdCount == 1u && writeSurfId != 0u) {
        nm_v2_bb_async_bump_mru(tr, writeSurfId);
    }
}
