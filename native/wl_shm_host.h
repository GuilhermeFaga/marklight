#ifndef MARKLIGHT_WL_SHM_HOST_H
#define MARKLIGHT_WL_SHM_HOST_H

#include <stdint.h>

typedef struct MlEvent {
    uint32_t kind;   /* 1=Resize(a=w,b=h), 2=Close, 3=MouseDown, 4=MouseUp, 5=MouseMove, 6=Scroll, 7=Key, 8=Text, 9=MouseLeave */
    uint32_t mods;   /* bit0=Shift, bit1=Ctrl, bit2=Alt, bit3=Super; MouseDown/Up bits 8..10=button */
    int32_t  a;
    int32_t  b;
} MlEvent;

int32_t  ml_host_has_display(void);
uint64_t ml_host_open(uint32_t w, uint32_t h, const uint8_t *title, uint64_t title_len);
void     ml_host_close(uint64_t host);
uint32_t ml_host_width(uint64_t host);
uint32_t ml_host_height(uint64_t host);
uint32_t ml_host_scale120(uint64_t host);
int32_t  ml_host_poll(uint64_t host, int32_t timeout_ms, MlEvent *out_buf, uint32_t cap);
void     ml_host_begin_frame(uint64_t host, uint32_t bg_argb);
void     ml_host_clip_push(uint64_t host, int32_t x, int32_t y, int32_t w, int32_t h);
void     ml_host_clip_pop(uint64_t host);
void     ml_host_fill_rect(uint64_t host, int32_t x, int32_t y, int32_t w, int32_t h,
                           uint32_t fill_argb, uint32_t border_argb, int32_t border_w, int32_t radius);
int32_t  ml_host_draw_text(uint64_t host, int32_t x, int32_t y, const uint8_t *utf8, uint64_t len,
                           float size_px, uint32_t face, uint32_t fg_argb);
int32_t  ml_host_measure_text(uint64_t host, const uint8_t *utf8, uint64_t len,
                              float size_px, uint32_t face);
int32_t  ml_host_hit_char(uint64_t host, const uint8_t *utf8, uint64_t len,
                          float size_px, uint32_t face, int32_t target_x);
void     ml_host_draw_line(uint64_t host, float x0, float y0, float x1, float y1,
                           float thickness, uint32_t argb);
void     ml_host_draw_icon(uint64_t host, uint32_t icon_id, int32_t x, int32_t y,
                           int32_t size, uint32_t argb);
void     ml_host_set_cursor(uint64_t host, uint32_t shape);
void     ml_host_clipboard_set(uint64_t host, const uint8_t *utf8, uint64_t len);
int32_t  ml_host_clipboard_get(uint64_t host, uint8_t *out_buf, uint32_t cap);
int32_t  ml_host_present(uint64_t host);
uint64_t ml_host_now_ms(void);

#endif /* MARKLIGHT_WL_SHM_HOST_H */
