// Host unit test for nm_bb_async_policy.h
#include <assert.h>
#include <stdio.h>
#include "nm_bb_async_policy.h"

static void test_record_ext_surf_id(void) {
    uint32_t ids[2] = {0u, 0u};
    uint8_t count = 0u;

    nm_v2_bb_async_record_ext_surf_id(ids, &count, 101u);
    assert(count == 1u && ids[0] == 101u);
    // Duplicate same ID stays count=1
    nm_v2_bb_async_record_ext_surf_id(ids, &count, 101u);
    assert(count == 1u && ids[0] == 101u);
    // Second distinct ID
    nm_v2_bb_async_record_ext_surf_id(ids, &count, 202u);
    assert(count == 2u && ids[0] == 101u && ids[1] == 202u);
    nm_v2_bb_async_record_ext_surf_id(ids, &count, 202u);
    assert(count == 2u);
    // Third distinct ID -> overflow marker (3)
    nm_v2_bb_async_record_ext_surf_id(ids, &count, 303u);
    assert(count == kNmBbAsyncMultiOrUnknown);
    // Unknown ID (0) -> overflow marker (3)
    ids[0] = 0u; ids[1] = 0u; count = 0u;
    nm_v2_bb_async_record_ext_surf_id(ids, &count, 0u);
    assert(count == kNmBbAsyncMultiOrUnknown);
    // Valid then unknown -> overflow
    ids[0] = 0u; ids[1] = 0u; count = 0u;
    nm_v2_bb_async_record_ext_surf_id(ids, &count, 42u);
    assert(count == 1u);
    nm_v2_bb_async_record_ext_surf_id(ids, &count, 0u);
    assert(count == kNmBbAsyncMultiOrUnknown);
}

static void test_default_offscreen_only_no_ext_race(void) {
    NmV2BbAsyncTracker tr;
    nm_v2_bb_async_tracker_init(&tr);

    // Default safe iOS backboardd config: offscreenEnabled=true, extSurfaceEnabled=false
    // Offscreen scratch CBs still offload safely (pendingSubmissions <= 2)
    assert(nm_v2_bb_async_decide(&tr, true, false, false, 0u, 0u, false, 0u, false) == kNmBbAsyncOffscreen);
    assert(nm_v2_bb_async_decide(&tr, true, false, false, 0u, 0u, false, 2u, false) == kNmBbAsyncOffscreen);
    assert(nm_v2_bb_async_decide(&tr, true, false, false, 0u, 0u, false, 3u, false) == kNmBbAsyncSkipQDepth);

    // External IOSurface writes MUST stay inline even when warmed, preventing SwapEnd race flicker
    nm_v2_bb_async_on_commit(&tr, false, true, 1u, 10u);
    assert(nm_v2_bb_async_is_warmed(&tr, 10u));
    assert(nm_v2_bb_async_decide(&tr, true, false, true, 1u, 10u, false, 0u, false) == kNmBbAsyncSkipDisabled);
    assert(nm_v2_bb_async_decide(&tr, true, false, true, 2u, 10u, false, 0u, false) == kNmBbAsyncSkipDisabled);
    assert(tr.lastAsyncSurfId == 0u);

    // Offscreen async followed by inline external commit keeps lastAsyncSurfId == 0u
    nm_v2_bb_async_on_commit(&tr, true, false, 0u, 0u);
    assert(tr.lastAsyncSurfId == 0u);
    assert(nm_v2_bb_async_decide(&tr, true, false, true, 1u, 10u, false, 0u, false) == kNmBbAsyncSkipDisabled);
    nm_v2_bb_async_on_commit(&tr, false, true, 1u, 10u);
    assert(tr.lastAsyncSurfId == 0u);

    // Full kill-switch (false, false) disables both paths
    assert(nm_v2_bb_async_decide(&tr, false, false, false, 0u, 0u, false, 0u, false) == kNmBbAsyncSkipDisabled);
    assert(nm_v2_bb_async_decide(&tr, false, false, true, 1u, 10u, false, 0u, false) == kNmBbAsyncSkipDisabled);

    // Diagnostic edge case: (false, true) disables offscreen while allowing warmed ext
    assert(nm_v2_bb_async_decide(&tr, false, true, false, 0u, 0u, false, 0u, false) == kNmBbAsyncSkipDisabled);
    assert(nm_v2_bb_async_decide(&tr, false, true, true, 1u, 10u, false, 0u, false) == kNmBbAsyncExtSurface);
}

static void test_cold_to_warm_and_swapchains(void) {
    NmV2BbAsyncTracker tr;
    nm_v2_bb_async_tracker_init(&tr);

    // Kill-switch disabled
    assert(nm_v2_bb_async_decide(&tr, false, false, false, 0u, 0u, false, 0u, false) == kNmBbAsyncSkipDisabled);
    assert(nm_v2_bb_async_decide(&tr, false, false, true, 1u, 10u, false, 0u, false) == kNmBbAsyncSkipDisabled);

    // Blockers and event signals
    assert(nm_v2_bb_async_decide(&tr, true, true, false, 0u, 0u, false, 0u, true) == kNmBbAsyncSkipBlocker);
    assert(nm_v2_bb_async_decide(&tr, true, true, true, 1u, 10u, false, 0u, true) == kNmBbAsyncSkipBlocker);
    assert(nm_v2_bb_async_decide(&tr, true, true, false, 0u, 0u, true, 0u, false) == kNmBbAsyncSkipEventSignal);
    assert(nm_v2_bb_async_decide(&tr, true, true, true, 1u, 10u, true, 0u, false) == kNmBbAsyncSkipEventSignal);

    // Offscreen queue depth gate (<= 2 allowed, > 2 skipped)
    assert(nm_v2_bb_async_decide(&tr, true, true, false, 0u, 0u, false, 0u, false) == kNmBbAsyncOffscreen);
    assert(nm_v2_bb_async_decide(&tr, true, true, false, 0u, 0u, false, 2u, false) == kNmBbAsyncOffscreen);
    assert(nm_v2_bb_async_decide(&tr, true, true, false, 0u, 0u, false, 3u, false) == kNmBbAsyncSkipQDepth);

    // One-shot / cold external surface (e.g. nm-grab-screen) always runs inline
    assert(nm_v2_bb_async_decide(&tr, true, true, true, 1u, 10u, false, 0u, false) == kNmBbAsyncSkipColdSurf);
    nm_v2_bb_async_on_commit(&tr, false, true, 1u, 10u);
    assert(nm_v2_bb_async_is_warmed(&tr, 10u));
    assert(tr.lastAsyncSurfId == 0u);

    // Warmed 10 -> allowed async once; consecutive second CB on same 10 -> blocked
    assert(nm_v2_bb_async_decide(&tr, true, true, true, 1u, 10u, false, 0u, false) == kNmBbAsyncExtSurface);
    nm_v2_bb_async_on_commit(&tr, true, true, 1u, 10u);
    assert(tr.lastAsyncSurfId == 10u);
    assert(nm_v2_bb_async_decide(&tr, true, true, true, 1u, 10u, false, 0u, false) == kNmBbAsyncSkipSameSurf);
    // Inline commit clears lastAsyncSurfId so next write to 10 can offload again
    nm_v2_bb_async_on_commit(&tr, false, true, 1u, 10u);
    assert(tr.lastAsyncSurfId == 0u);
    assert(nm_v2_bb_async_decide(&tr, true, true, true, 1u, 10u, false, 0u, false) == kNmBbAsyncExtSurface);

    // 2-slot rotating swapchain (10, 20): warm 20 inline, then alternate endlessly async
    assert(nm_v2_bb_async_decide(&tr, true, true, true, 1u, 20u, false, 0u, false) == kNmBbAsyncSkipColdSurf);
    nm_v2_bb_async_on_commit(&tr, false, true, 1u, 20u);
    for (int f = 0; f < 10; ++f) {
        uint32_t sid = (f & 1) ? 20u : 10u;
        assert(nm_v2_bb_async_decide(&tr, true, true, true, 1u, sid, false, 1u, false) == kNmBbAsyncExtSurface);
        nm_v2_bb_async_on_commit(&tr, true, true, 1u, sid);
    }

    // Ext surface queue depth gate (<= 1 allowed, > 1 skipped)
    assert(nm_v2_bb_async_decide(&tr, true, true, true, 1u, 20u, false, 2u, false) == kNmBbAsyncSkipQDepth);

    // Multi or unknown surface ID always skipped
    assert(nm_v2_bb_async_decide(&tr, true, true, true, 0u, 0u, false, 0u, false) == kNmBbAsyncSkipMultiOrUnknownSurf);
    assert(nm_v2_bb_async_decide(&tr, true, true, true, 2u, 10u, false, 0u, false) == kNmBbAsyncSkipMultiOrUnknownSurf);
    assert(nm_v2_bb_async_decide(&tr, true, true, true, 3u, 10u, false, 0u, false) == kNmBbAsyncSkipMultiOrUnknownSurf);
    assert(nm_v2_bb_async_decide(&tr, true, true, true, 1u, 0u, false, 0u, false) == kNmBbAsyncSkipMultiOrUnknownSurf);

    // 3-slot rotating swapchain (10, 20, 30)
    assert(nm_v2_bb_async_decide(&tr, true, true, true, 1u, 30u, false, 0u, false) == kNmBbAsyncSkipColdSurf);
    nm_v2_bb_async_on_commit(&tr, false, true, 1u, 30u);
    const uint32_t ring3[3] = {10u, 20u, 30u};
    for (int f = 0; f < 30; ++f) {
        uint32_t sid = ring3[f % 3];
        NmV2BbAsyncReason r = nm_v2_bb_async_decide(&tr, true, true, true, 1u, sid, false, 0u, false);
        assert(r == kNmBbAsyncExtSurface);
        nm_v2_bb_async_on_commit(&tr, true, true, 1u, sid);
    }

    // Offscreen async does not clobber lastAsyncSurfId (prevents same-frame ext CB1 -> offscreen -> ext CB2 hazard)
    assert(tr.lastAsyncSurfId == 30u);
    assert(nm_v2_bb_async_decide(&tr, true, true, false, 0u, 0u, false, 1u, false) == kNmBbAsyncOffscreen);
    nm_v2_bb_async_on_commit(&tr, true, false, 0u, 0u);
    assert(tr.lastAsyncSurfId == 30u);
    assert(nm_v2_bb_async_decide(&tr, true, true, true, 1u, 30u, false, 0u, false) == kNmBbAsyncSkipSameSurf);
    // An inline offscreen drain clears lastAsyncSurfId safely
    nm_v2_bb_async_on_commit(&tr, false, false, 0u, 0u);
    assert(tr.lastAsyncSurfId == 0u);
}

static void test_mru_eviction_screenshot_storm(void) {
    NmV2BbAsyncTracker tr;
    nm_v2_bb_async_tracker_init(&tr);

    // Warm 3 swapchain surfaces: 100, 101, 102
    for (uint32_t s = 100u; s <= 102u; ++s) {
        nm_v2_bb_async_on_commit(&tr, false, true, 1u, s);
    }
    assert(tr.warmedCount == 3u);

    // 14 one-shot screenshot surfaces push total to 17 -> oldest (100) evicted unless refreshed
    for (uint32_t s = 1000u; s < 1013u; ++s) {
        nm_v2_bb_async_on_commit(&tr, false, true, 1u, s);
    }
    assert(tr.warmedCount == kNmBbAsyncWarmCap);
    // 100, 101, 102 are all still resident at slots 15, 14, 13
    assert(nm_v2_bb_async_is_warmed(&tr, 100u));
    // Refresh 100, then push 2 more screenshots -> 101 evicted, 100 retained
    nm_v2_bb_async_on_commit(&tr, true, true, 1u, 100u);
    nm_v2_bb_async_on_commit(&tr, false, true, 1u, 2000u);
    nm_v2_bb_async_on_commit(&tr, false, true, 1u, 2001u);
    assert(nm_v2_bb_async_is_warmed(&tr, 100u));
    assert(!nm_v2_bb_async_is_warmed(&tr, 101u));
    assert(!nm_v2_bb_async_is_warmed(&tr, 102u));
    assert(nm_v2_bb_async_decide(&tr, true, true, true, 1u, 101u, false, 0u, false) == kNmBbAsyncSkipColdSurf);
}

int main(void) {
    test_record_ext_surf_id();
    test_default_offscreen_only_no_ext_race();
    test_cold_to_warm_and_swapchains();
    test_mru_eviction_screenshot_storm();
    printf("BB_ASYNC_POLICY_HOST_TESTS_OK\n");
    return 0;
}
