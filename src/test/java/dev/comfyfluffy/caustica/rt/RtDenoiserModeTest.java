package dev.comfyfluffy.caustica.rt;

import org.junit.jupiter.api.Test;

import static org.junit.jupiter.api.Assertions.assertEquals;

final class RtDenoiserModeTest {
    @Test
    void rayReconstructionRequiresDlssAndCannotPreemptOtherUpscalers() {
        assertEquals(RtDenoiserMode.DLSS_RR,
                RtDenoiserMode.resolve("dlss_rr", true, true, false, false));
        assertEquals(RtDenoiserMode.AVSGF,
                RtDenoiserMode.resolve("dlss_rr", true, true, true, false));
        assertEquals(RtDenoiserMode.AVSGF,
                RtDenoiserMode.resolve("dlss_rr", true, true, false, true));
        assertEquals(RtDenoiserMode.AVSGF,
                RtDenoiserMode.resolve("dlss_rr", false, true, false, false));
        assertEquals(RtDenoiserMode.AVSGF,
                RtDenoiserMode.resolve("dlss_rr", true, false, false, false));
    }

    @Test
    void builtInDenoisersRemainSelectableWithOtherUpscalers() {
        assertEquals(RtDenoiserMode.AVSGF,
                RtDenoiserMode.resolve("avsgf", false, false, true, false));
        assertEquals(RtDenoiserMode.SVGF,
                RtDenoiserMode.resolve("svgf", false, false, false, true));
    }
}
