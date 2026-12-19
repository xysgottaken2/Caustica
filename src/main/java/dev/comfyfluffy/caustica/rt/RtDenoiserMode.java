package dev.comfyfluffy.caustica.rt;

import dev.comfyfluffy.caustica.CausticaConfig;

/** Denoiser choices exposed in the RT settings screen and consumed by the composite renderer. */
public enum RtDenoiserMode {
    DLSS_RR("dlss_rr"),
    AVSGF("avsgf"),
    SVGF("svgf"),
    BMFR("bmfr");

    private final String configValue;

    RtDenoiserMode(String configValue) {
        this.configValue = configValue;
    }

    public String configValue() {
        return configValue;
    }

    public static RtDenoiserMode selected() {
        String configured = CausticaConfig.Rt.Denoise.MODE.value();
        for (RtDenoiserMode mode : values()) {
            if (mode.configValue.equals(configured)) {
                if (mode == DLSS_RR && (!CausticaConfig.Rt.DlssRr.ENABLED.value()
                        || !CausticaConfig.Rt.Composite.DENOISER.value())) {
                    return SVGF;
                }
                return mode;
            }
        }
        return SVGF;
    }

    /** Temporal variance-guided filtering is shared by SVGF and its adaptive AVSGF variant. */
    public boolean usesTemporalVarianceFilter() {
        return this == AVSGF || this == SVGF;
    }
}
