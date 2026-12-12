#include "JXRGlue.h"
#include <stdlib.h>
#include <string.h>

typedef struct {
    U8 *pixels;
    U32 width, height, format, stride;
} AivJxrPixels;

void aiv_jxr_free(U8 *pixels) {
    free(pixels);
}

int aiv_jxr_set_limit(size_t limit) {
    return PKAlloc_SetLimit(limit);
}

int aiv_jxr_decode(const U8 *input, size_t len, U32 target, size_t budget, AivJxrPixels *out) {
    PKImageDecode *decoder = NULL;
    struct WMPStream *stream = NULL;
    PKPixelFormatGUID pixel_format;
    I32 width = 0, height = 0;
    U32 channels = 0, format = 0, has_alpha = 0;
    U32 divisor = 1, longest;
    size_t bytes;
    PKRect rect = {0};
    int result = -1;

    if (len < 8 || input[0] != 'I' || input[1] != 'I' || input[2] != 0xbc || input[3] > 1)
        return -1;
    if (CreateWS_Memory(&stream, (void *)input, len) != WMP_errSuccess) return -1;
    if (PKImageDecode_Create_WMP(&decoder) != WMP_errSuccess) goto done;
    if (decoder->Initialize(decoder, stream) != WMP_errSuccess) goto done;
    if (decoder->GetSize(decoder, &width, &height) != WMP_errSuccess) goto done;
    if (width <= 0 || height <= 0 || width > 32768 || height > 32768) goto done;
    if (decoder->WMP.fOrientationFromContainer && decoder->WMP.oOrientationFromContainer != O_NONE)
        goto done;
    if (decoder->GetPixelFormat(decoder, &pixel_format) != WMP_errSuccess) goto done;

#define IS(name) (memcmp(&pixel_format, &GUID_PKPixelFormat##name, sizeof(pixel_format)) == 0)
    if (IS(128bppRGBAFloat)) { format = 1; channels = 16; has_alpha = 1; }
    else if (IS(64bppRGBAHalf)) { format = 2; channels = 8; has_alpha = 1; }
    else if (IS(32bppRGBA)) { format = 3; channels = 4; has_alpha = 1; }
    else if (IS(32bppBGRA)) { format = 4; channels = 4; has_alpha = 1; }
    else if (IS(24bppRGB)) { format = 5; channels = 3; }
    else if (IS(24bppBGR)) { format = 6; channels = 3; }
    else if (IS(8bppGray)) { format = 7; channels = 1; }
    else if (IS(32bppBGR)) { format = 8; channels = 4; }
    else if (IS(128bppRGBFloat)) { format = 9; channels = 16; }
    else if (IS(64bppRGBHalf)) { format = 10; channels = 8; }
    else goto done;
#undef IS

    longest = (U32)(width > height ? width : height);
    if (target != 0) {
        // Only 1/4 and 1/16 skip frequency bands in jxrlib. Stay above target.
        if (width >= 16 && (longest + 15) / 16 >= target) divisor = 16;
        else if (width >= 4 && (longest + 3) / 4 >= target) divisor = 4;
    }
    out->width = ((U32)width + divisor - 1) / divisor;
    out->height = ((U32)height + divisor - 1) / divisor;
    out->stride = out->width * channels;
    bytes = (size_t)out->stride * out->height;
    if (bytes > budget || (size_t)out->width * out->height * 4 > budget - bytes)
        goto done;
    out->pixels = calloc(1, bytes);
    if (out->pixels == NULL) goto done;

    decoder->WMP.wmiSCP.uAlphaMode = has_alpha ? 2 : 0;
    decoder->WMP.wmiI.cThumbnailWidth = out->width;
    decoder->WMP.wmiI.cThumbnailHeight = out->height;
    decoder->WMP.wmiI.cROILeftX = 0;
    decoder->WMP.wmiI.cROITopY = 0;
    decoder->WMP.wmiI.cROIWidth = out->width;
    decoder->WMP.wmiI.cROIHeight = out->height;
    decoder->WMP.wmiI.oOrientation = O_NONE;
    out->format = format;
    rect.Width = out->width;
    rect.Height = out->height;
    result = decoder->Copy(decoder, &rect, out->pixels, out->stride);

done:
    if (decoder != NULL) decoder->Release(&decoder);
    if (stream != NULL) stream->Close(&stream);
    return result;
}
