# The port of the driver (src/drivers/sipeed_slogic_analyzer). Its C is not
# sigrok's: Sipeed's, proposed in sigrok pull request 275, which
# oxrok/libsigrok carries, so SIGROK_SRC/libsigrok must be a checkout of
# that fork's oxrok branch.
MAP["src/drivers/sipeed_slogic_analyzer/mod.rs"] = (
    ["libsigrok/src/hardware/sipeed-slogic-analyzer/api.c",
     "libsigrok/src/hardware/sipeed-slogic-analyzer/protocol.c (the acquisition)",
     "libsigrok/src/hardware/sipeed-slogic-analyzer/slogic/slogic_usb.c (the open and the capture)"],
    INDEPENDENT)
MAP["src/drivers/sipeed_slogic_analyzer/protocol.rs"] = (
    ["libsigrok/src/hardware/sipeed-slogic-analyzer/slogic/slogic.c",
     "libsigrok/src/hardware/sipeed-slogic-analyzer/slogic/slogic.h",
     "libsigrok/src/hardware/sipeed-slogic-analyzer/slogic/slogic_data.c (the samples, the trigger, the report)",
     "libsigrok/src/hardware/sipeed-slogic-analyzer/slogic/slogic_usb.c (the transfers)",
     "libsigrok/src/hardware/sipeed-slogic-analyzer/slogic/slogic16u3.c",
     "libsigrok/src/hardware/sipeed-slogic-analyzer/slogic/slogic32u3.c"],
    INDEPENDENT)
