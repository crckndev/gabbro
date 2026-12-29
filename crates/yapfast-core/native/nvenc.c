/* NVIDIA's encoder, fed from a texture already on the graphics card.
 *
 * hwenc.c reaches the same encoder through FFmpeg, from pictures in memory:
 * each goes up to the card again, through a CUDA context that alone takes
 * about 100 MB. Here a Direct3D 11 texture is registered with the encoder once
 * and every picture is drawn into it, so nothing of a shared screen passes
 * through memory but the encoded frames. The settings are hwenc.c's: low
 * latency, no B-frames, a frame out for each one in, the bit rate capped over
 * half a second, and parameter sets before each IDR. */
#ifdef _WIN32
#include <windows.h>

#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "ffnvcodec/nvEncodeAPI.h"

/* The codecs, as Rust numbers them. */
enum { CODEC_H264, CODEC_HEVC, CODEC_AV1 };

typedef NVENCSTATUS(NVENCAPI* create_instance)(NV_ENCODE_API_FUNCTION_LIST*);
typedef NVENCSTATUS(NVENCAPI* max_version)(uint32_t*);

struct yapfast_nvenc {
    HMODULE library;
    NV_ENCODE_API_FUNCTION_LIST api;
    void* session;
    NV_ENC_INITIALIZE_PARAMS settings;
    NV_ENC_CONFIG config;
    NV_ENC_REGISTERED_PTR input;
    NV_ENC_OUTPUT_PTR output;
    uint32_t width, height;
    uint32_t index;
    /* The last frame, in the driver's memory until it's copied out. */
    const void* held;
    size_t held_size;
};

static void set_rate(struct yapfast_nvenc* h, unsigned kbps) {
    NV_ENC_RC_PARAMS* rate = &h->config.rcParams;
    rate->averageBitRate = kbps * 1000;
    rate->maxBitRate = kbps * 1000;
    rate->vbvBufferSize = kbps * 500;
    rate->vbvInitialDelay = kbps * 500 * 3 / 4;
}

/* libyuv's colours, which every picture of Gabbro's goes by: BT.601's
 * limited range. Both codecs' structures name the fields alike. */
#define COLOURS(vui)                                                              \
    do {                                                                          \
        (vui)->videoSignalTypePresentFlag = 1;                                    \
        (vui)->videoFormat = NV_ENC_VUI_VIDEO_FORMAT_UNSPECIFIED;                 \
        (vui)->videoFullRangeFlag = 0;                                            \
        (vui)->colourDescriptionPresentFlag = 1;                                  \
        (vui)->colourPrimaries = NV_ENC_VUI_COLOR_PRIMARIES_SMPTE170M;            \
        (vui)->transferCharacteristics = NV_ENC_VUI_TRANSFER_CHARACTERISTIC_SMPTE170M; \
        (vui)->colourMatrix = NV_ENC_VUI_MATRIX_COEFFS_SMPTE170M;                 \
    } while (0)

static int same(const GUID* a, const GUID* b) { return !memcmp(a, b, sizeof *a); }

/* Whether the card encodes `codec`. */
static int encodes(struct yapfast_nvenc* h, const GUID* codec) {
    uint32_t count = 0;
    if (h->api.nvEncGetEncodeGUIDCount(h->session, &count) != NV_ENC_SUCCESS || !count || count > 64)
        return 0;
    GUID offered[64];
    if (h->api.nvEncGetEncodeGUIDs(h->session, offered, count, &count) != NV_ENC_SUCCESS)
        return 0;
    for (uint32_t i = 0; i < count; i++)
        if (same(&offered[i], codec))
            return 1;
    return 0;
}

static const char* open_session(struct yapfast_nvenc* h, void* device, void* texture, unsigned codec_id, unsigned fps,
                                unsigned kbps, unsigned high_quality) {
    h->library = LoadLibraryExW(L"nvEncodeAPI64.dll", NULL, LOAD_LIBRARY_SEARCH_SYSTEM32);
    if (!h->library)
        return "no NVIDIA encoder here";
    create_instance create = (create_instance)(void*)GetProcAddress(h->library, "NvEncodeAPICreateInstance");
    max_version newest = (max_version)(void*)GetProcAddress(h->library, "NvEncodeAPIGetMaxSupportedVersion");
    uint32_t version = 0;
    if (!create || !newest || newest(&version) != NV_ENC_SUCCESS)
        return "the NVIDIA driver has no encoder";
    if (version < (NVENCAPI_MAJOR_VERSION << 4 | NVENCAPI_MINOR_VERSION))
        return "the NVIDIA driver is too old";
    h->api.version = NV_ENCODE_API_FUNCTION_LIST_VER;
    if (create(&h->api) != NV_ENC_SUCCESS)
        return "the NVIDIA encoder didn't load";
    NV_ENC_OPEN_ENCODE_SESSION_EX_PARAMS open = {0};
    open.version = NV_ENC_OPEN_ENCODE_SESSION_EX_PARAMS_VER;
    open.deviceType = NV_ENC_DEVICE_TYPE_DIRECTX;
    open.device = device;
    open.apiVersion = NVENCAPI_VERSION;
    if (h->api.nvEncOpenEncodeSessionEx(&open, &h->session) != NV_ENC_SUCCESS) {
        /* A session that failed to open may still have a handle to close. */
        return "the NVIDIA encoder has no session free";
    }
    const GUID codec = codec_id == CODEC_H264   ? NV_ENC_CODEC_H264_GUID
                       : codec_id == CODEC_HEVC ? NV_ENC_CODEC_HEVC_GUID
                                                : NV_ENC_CODEC_AV1_GUID;
    if (!encodes(h, &codec))
        return "this NVIDIA card doesn't encode it";
    const GUID preset = high_quality ? NV_ENC_PRESET_P5_GUID : NV_ENC_PRESET_P4_GUID;
    NV_ENC_PRESET_CONFIG defaults = {0};
    defaults.version = NV_ENC_PRESET_CONFIG_VER;
    defaults.presetCfg.version = NV_ENC_CONFIG_VER;
    if (h->api.nvEncGetEncodePresetConfigEx(h->session, codec, preset, NV_ENC_TUNING_INFO_LOW_LATENCY, &defaults) !=
        NV_ENC_SUCCESS)
        return "the NVIDIA encoder has no such preset";
    h->config = defaults.presetCfg;
    h->config.version = NV_ENC_CONFIG_VER;
    /* A new viewer waits at most this long for a picture. */
    const uint32_t gop = fps * 3;
    h->config.gopLength = gop;
    h->config.frameIntervalP = 1;
    NV_ENC_RC_PARAMS* rate = &h->config.rcParams;
    rate->rateControlMode = NV_ENC_PARAMS_RC_VBR;
    rate->multiPass = NV_ENC_MULTI_PASS_DISABLED;
    rate->zeroReorderDelay = 1;
    rate->enableLookahead = 0;
    rate->lookaheadDepth = 0;
    set_rate(h, kbps);
    if (codec_id == CODEC_H264) {
        NV_ENC_CONFIG_H264* h264 = &h->config.encodeCodecConfig.h264Config;
        h->config.profileGUID = NV_ENC_H264_PROFILE_MAIN_GUID;
        h264->idrPeriod = gop;
        h264->repeatSPSPPS = 1;
        h264->sliceMode = 3;
        h264->sliceModeData = 1;
        h264->chromaFormatIDC = 1;
        h264->adaptiveTransformMode = NV_ENC_H264_ADAPTIVE_TRANSFORM_AUTOSELECT;
        COLOURS(&h264->h264VUIParameters);
    } else if (codec_id == CODEC_HEVC) {
        NV_ENC_CONFIG_HEVC* hevc = &h->config.encodeCodecConfig.hevcConfig;
        h->config.profileGUID = NV_ENC_HEVC_PROFILE_MAIN_GUID;
        hevc->idrPeriod = gop;
        hevc->repeatSPSPPS = 1;
        hevc->sliceMode = 3;
        hevc->sliceModeData = 1;
        hevc->chromaFormatIDC = 1;
        COLOURS(&hevc->hevcVUIParameters);
    } else {
        NV_ENC_CONFIG_AV1* av1 = &h->config.encodeCodecConfig.av1Config;
        h->config.profileGUID = NV_ENC_AV1_PROFILE_MAIN_GUID;
        av1->idrPeriod = gop;
        av1->repeatSeqHdr = 1;
        av1->chromaFormatIDC = 1;
        av1->colorPrimaries = NV_ENC_VUI_COLOR_PRIMARIES_SMPTE170M;
        av1->transferCharacteristics = NV_ENC_VUI_TRANSFER_CHARACTERISTIC_SMPTE170M;
        av1->matrixCoefficients = NV_ENC_VUI_MATRIX_COEFFS_SMPTE170M;
        av1->colorRange = 0;
    }
    NV_ENC_INITIALIZE_PARAMS* settings = &h->settings;
    settings->version = NV_ENC_INITIALIZE_PARAMS_VER;
    settings->encodeGUID = codec;
    settings->presetGUID = preset;
    settings->tuningInfo = NV_ENC_TUNING_INFO_LOW_LATENCY;
    settings->encodeWidth = settings->darWidth = settings->maxEncodeWidth = h->width;
    settings->encodeHeight = settings->darHeight = settings->maxEncodeHeight = h->height;
    settings->frameRateNum = fps;
    settings->frameRateDen = 1;
    settings->enablePTD = 1;
    settings->encodeConfig = &h->config;
    if (h->api.nvEncInitializeEncoder(h->session, settings) != NV_ENC_SUCCESS)
        return h->api.nvEncGetLastErrorString(h->session);
    NV_ENC_CREATE_BITSTREAM_BUFFER output = {0};
    output.version = NV_ENC_CREATE_BITSTREAM_BUFFER_VER;
    if (h->api.nvEncCreateBitstreamBuffer(h->session, &output) != NV_ENC_SUCCESS)
        return "the NVIDIA encoder has no room for its frames";
    h->output = output.bitstreamBuffer;
    NV_ENC_REGISTER_RESOURCE input = {0};
    input.version = NV_ENC_REGISTER_RESOURCE_VER;
    input.resourceType = NV_ENC_INPUT_RESOURCE_TYPE_DIRECTX;
    input.width = h->width;
    input.height = h->height;
    input.resourceToRegister = texture;
    input.bufferFormat = NV_ENC_BUFFER_FORMAT_NV12;
    input.bufferUsage = NV_ENC_INPUT_IMAGE;
    if (h->api.nvEncRegisterResource(h->session, &input) != NV_ENC_SUCCESS)
        return "the NVIDIA encoder can't read the picture";
    h->input = input.registeredResource;
    return NULL;
}

static void unlock(struct yapfast_nvenc* h) {
    if (h->held)
        h->api.nvEncUnlockBitstream(h->session, h->output);
    h->held = NULL;
    h->held_size = 0;
}

void yapfast_nvenc_free(struct yapfast_nvenc* h) {
    if (h->session) {
        unlock(h);
        if (h->input)
            h->api.nvEncUnregisterResource(h->session, h->input);
        if (h->output)
            h->api.nvEncDestroyBitstreamBuffer(h->session, h->output);
        h->api.nvEncDestroyEncoder(h->session);
    }
    /* The library stays loaded: the driver keeps threads in it. */
    free(h);
}

/* An encoder on `device`, an ID3D11Device of an NVIDIA card, that reads
 * `texture`, an NV12 ID3D11Texture2D of `width` by `height`; null, with why in
 * `report`, when it doesn't open. */
struct yapfast_nvenc* yapfast_nvenc_new(void* device, void* texture, unsigned codec_id, unsigned width, unsigned height,
                                        unsigned fps, unsigned kbps, unsigned high_quality, char* report,
                                        size_t report_size) {
    struct yapfast_nvenc* h = calloc(1, sizeof *h);
    if (!h)
        return NULL;
    h->width = width;
    h->height = height;
    const char* failed = open_session(h, device, texture, codec_id, fps, kbps, high_quality);
    if (!failed)
        return h;
    snprintf(report, report_size, "%s", failed);
    yapfast_nvenc_free(h);
    return NULL;
}

/* Encodes the picture in the texture now and waits for it. Returns its size, 0
 * when there was none, or a negative number on failure; the bytes wait for
 * `yapfast_nvenc_drain`. */
long yapfast_nvenc_encode(struct yapfast_nvenc* h, int keyframe, int* is_key) {
    unlock(h);
    *is_key = 0;
    NV_ENC_MAP_INPUT_RESOURCE map = {0};
    map.version = NV_ENC_MAP_INPUT_RESOURCE_VER;
    map.registeredResource = h->input;
    NVENCSTATUS status = h->api.nvEncMapInputResource(h->session, &map);
    if (status != NV_ENC_SUCCESS)
        return -(long)status;
    NV_ENC_PIC_PARAMS picture = {0};
    picture.version = NV_ENC_PIC_PARAMS_VER;
    picture.inputBuffer = map.mappedResource;
    picture.bufferFmt = map.mappedBufferFmt;
    picture.inputWidth = h->width;
    picture.inputHeight = h->height;
    picture.outputBitstream = h->output;
    picture.pictureStruct = NV_ENC_PIC_STRUCT_FRAME;
    picture.frameIdx = h->index;
    picture.inputTimeStamp = h->index++;
    if (keyframe)
        picture.encodePicFlags = NV_ENC_PIC_FLAG_FORCEIDR | NV_ENC_PIC_FLAG_OUTPUT_SPSPPS;
    status = h->api.nvEncEncodePicture(h->session, &picture);
    long size = 0;
    if (status == NV_ENC_SUCCESS) {
        NV_ENC_LOCK_BITSTREAM lock = {0};
        lock.version = NV_ENC_LOCK_BITSTREAM_VER;
        lock.outputBitstream = h->output;
        status = h->api.nvEncLockBitstream(h->session, &lock);
        if (status == NV_ENC_SUCCESS) {
            h->held = lock.bitstreamBufferPtr;
            h->held_size = lock.bitstreamSizeInBytes;
            size = (long)h->held_size;
            *is_key = lock.pictureType == NV_ENC_PIC_TYPE_IDR || lock.pictureType == NV_ENC_PIC_TYPE_I;
        }
    } else if (status == NV_ENC_ERR_NEED_MORE_INPUT) {
        status = NV_ENC_SUCCESS;
    }
    h->api.nvEncUnmapInputResource(h->session, map.mappedResource);
    return status == NV_ENC_SUCCESS ? size : -(long)status;
}

/* Copies the frame the last encode made into `out`, and gives it up. Returns
 * the size copied, or -1 when there's none or it doesn't fit. */
long yapfast_nvenc_drain(struct yapfast_nvenc* h, unsigned char* out, size_t capacity) {
    if (!h->held || h->held_size > capacity)
        return -1;
    const size_t size = h->held_size;
    memcpy(out, h->held, size);
    unlock(h);
    return (long)size;
}

/* Aims for `kbps` from the next frame on, without a keyframe. */
int yapfast_nvenc_set_bitrate(struct yapfast_nvenc* h, unsigned kbps) {
    set_rate(h, kbps);
    NV_ENC_RECONFIGURE_PARAMS change = {0};
    change.version = NV_ENC_RECONFIGURE_PARAMS_VER;
    change.reInitEncodeParams = h->settings;
    return h->api.nvEncReconfigureEncoder(h->session, &change) == NV_ENC_SUCCESS ? 0 : -1;
}
#else
typedef int yapfast_nvenc_is_for_windows;
#endif
