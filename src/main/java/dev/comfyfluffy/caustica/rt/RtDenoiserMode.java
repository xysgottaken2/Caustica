package dev.comfyfluffy.caustica.rt;

import dev.comfyfluffy.caustica.CausticaConfig;

/** Denoiser choices exposed in the RT settings screen and consumed by the composite renderer. */
public enum RtDenoiserMode {
    DLSS_RR("dlss_rr"),
    AVSGF("avsgf"),
    SVGF("svgf");

    private final String configValue;

    RtDenoiserMode(String configValue) {
        this.configValue = configValue;
    }

    public String configValue() {
        return configValue;
    }

    public static RtDenoiserMode selected() {
        return resolve(CausticaConfig.Rt.Denoise.MODE.get(),
                CausticaConfig.Rt.DlssRr.ENABLED.value(), CausticaConfig.Rt.Composite.DENOISER.value(),
                CausticaConfig.Rt.Fsr.ENABLED.value(), CausticaConfig.Rt.Xess.ENABLED.value());
    }

    static RtDenoiserMode resolve(String configured, boolean dlssEnabled, boolean rrEnabled,
                                  boolean fsrEnabled, boolean xessEnabled) {
        for (RtDenoiserMode mode : values()) {
            if (mode.configValue.equals(configured)) {
                if (mode == DLSS_RR && (!dlssEnabled || !rrEnabled || fsrEnabled || xessEnabled)) {
                    // Ray Reconstruction owns the full DLSS path; never allow a stale RR toggle to
                    // preempt an explicitly selected FSR/XeSS upscaler.
                    return AVSGF;
                }
                return mode;
            }
        }
        return SVGF;
    }

    /** AVSGF and SVGF share geometry-validated temporal reprojection. */
    public boolean usesTemporalVarianceFilter() {
        return this == AVSGF || this == SVGF;
    }
}
