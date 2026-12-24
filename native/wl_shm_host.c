/*
 * Ultra-low-RAM native Linux Wayland host for Marklight.
 *
 * Wayland (wl_shm + xdg-shell + fractional-scale + viewporter + cursor-shape
 * + data-device), xkbcommon (with compose) and FreeType2 are all loaded at
 * runtime with dlopen(), so this translation unit compiles with no -dev
 * headers and links only against libc / libm / libdl.
 */
#include "wl_shm_host.h"

#include <dlfcn.h>
#include <errno.h>
#include <fcntl.h>
#include <linux/input-event-codes.h>
#include <math.h>
#include <poll.h>
#include <signal.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/syscall.h>
#include <time.h>
#include <unistd.h>

/* Provided by glibc in default-source mode; declared here so strict
   -std=c23 builds need no feature-test macros. */
extern long syscall(long number, ...);
extern int clock_gettime(int clockid, struct timespec *tp);
#ifndef CLOCK_MONOTONIC
#define CLOCK_MONOTONIC 1
#endif

/* -------------------------------------------------------------------------- */
/* Minimal Wayland ABI declarations                                           */
/* -------------------------------------------------------------------------- */

struct wl_display;
struct wl_registry;
struct wl_compositor;
struct wl_surface;
struct wl_shm;
struct wl_shm_pool;
struct wl_buffer;
struct wl_seat;
struct wl_pointer;
struct wl_keyboard;
struct wl_output;
struct wl_callback;
struct xdg_wm_base;
struct xdg_surface;
struct xdg_toplevel;
struct zxdg_decoration_manager_v1;
struct zxdg_toplevel_decoration_v1;
struct wp_fractional_scale_manager_v1;
struct wp_fractional_scale_v1;
struct wp_viewporter;
struct wp_viewport;
struct wp_cursor_shape_manager_v1;
struct wp_cursor_shape_device_v1;
struct wl_data_device_manager;
struct wl_data_device;
struct wl_data_offer;
struct wl_data_source;

struct wl_interface;

struct wl_message {
    const char *name;
    const char *signature;
    const struct wl_interface **types;
};

struct wl_interface {
    const char *name;
    int version;
    int method_count;
    const struct wl_message *methods;
    int event_count;
    const struct wl_message *events;
};

struct wl_array {
    size_t size;
    size_t alloc;
    void *data;
};

static const struct wl_interface *k_no_types[8];

/* Protocol interface tables needed to send requests with custom protocols
   or interfaces whose tables are not exported by libwayland. */
static const struct wl_message xdg_wm_base_requests[] = {
    { "destroy", "", k_no_types },
    { "create_positioner", "n", k_no_types },
    { "get_xdg_surface", "no", k_no_types },
    { "pong", "u", k_no_types },
};
static const struct wl_message xdg_wm_base_events[] = {
    { "ping", "u", k_no_types },
};
static const struct wl_interface xdg_wm_base_interface = {
    "xdg_wm_base", 7, 4, xdg_wm_base_requests, 1, xdg_wm_base_events
};

static const struct wl_message xdg_surface_requests[] = {
    { "destroy", "", k_no_types },
    { "get_toplevel", "n", k_no_types },
    { "get_popup", "n?oo", k_no_types },
    { "set_window_geometry", "iiii", k_no_types },
    { "ack_configure", "u", k_no_types },
};
static const struct wl_message xdg_surface_events[] = {
    { "configure", "u", k_no_types },
};
static const struct wl_interface xdg_surface_interface = {
    "xdg_surface", 7, 5, xdg_surface_requests, 1, xdg_surface_events
};

static const struct wl_message xdg_toplevel_requests[] = {
    { "destroy", "", k_no_types },
    { "set_parent", "?o", k_no_types },
    { "set_title", "s", k_no_types },
    { "set_app_id", "s", k_no_types },
    { "show_window_menu", "ouii", k_no_types },
    { "move", "ou", k_no_types },
    { "resize", "ouu", k_no_types },
    { "set_max_size", "ii", k_no_types },
    { "set_min_size", "ii", k_no_types },
    { "set_maximized", "", k_no_types },
    { "unset_maximized", "", k_no_types },
    { "set_fullscreen", "?o", k_no_types },
    { "unset_fullscreen", "", k_no_types },
    { "set_minimized", "", k_no_types },
};
static const struct wl_message xdg_toplevel_events[] = {
    { "configure", "iia", k_no_types },
    { "close", "", k_no_types },
    { "configure_bounds", "4ii", k_no_types },
    { "wm_capabilities", "5a", k_no_types },
};
static const struct wl_interface xdg_toplevel_interface = {
    "xdg_toplevel", 7, 14, xdg_toplevel_requests, 4, xdg_toplevel_events
};

static const struct wl_message decoration_manager_requests[] = {
    { "destroy", "", k_no_types },
    { "get_toplevel_decoration", "no", k_no_types },
};
static const struct wl_interface zxdg_decoration_manager_v1_interface = {
    "zxdg_decoration_manager_v1", 1, 2, decoration_manager_requests, 0, NULL
};

static const struct wl_message toplevel_decoration_requests[] = {
    { "destroy", "", k_no_types },
    { "set_mode", "u", k_no_types },
    { "unset_mode", "", k_no_types },
};
static const struct wl_message toplevel_decoration_events[] = {
    { "configure", "u", k_no_types },
};
static const struct wl_interface zxdg_toplevel_decoration_v1_interface = {
    "zxdg_toplevel_decoration_v1", 1, 3, toplevel_decoration_requests,
    1, toplevel_decoration_events
};

/* wp_fractional_scale_v1 (staging protocol). */
static const struct wl_message frac_mgr_requests[] = {
    { "destroy", "", k_no_types },
    { "get_fractional_scale", "no", k_no_types },
};
static const struct wl_interface wp_fractional_scale_manager_v1_interface = {
    "wp_fractional_scale_manager_v1", 1, 2, frac_mgr_requests, 0, NULL
};
static const struct wl_message frac_requests[] = {
    { "destroy", "", k_no_types },
};
static const struct wl_message frac_events[] = {
    { "preferred_scale", "u", k_no_types },
};
static const struct wl_interface wp_fractional_scale_v1_interface = {
    "wp_fractional_scale_v1", 1, 1, frac_requests, 1, frac_events
};

/* wp_viewporter. */
static const struct wl_message viewporter_requests[] = {
    { "destroy", "", k_no_types },
    { "get_viewport", "no", k_no_types },
};
static const struct wl_interface wp_viewporter_interface = {
    "wp_viewporter", 1, 2, viewporter_requests, 0, NULL
};
static const struct wl_message viewport_requests[] = {
    { "destroy", "", k_no_types },
    { "set_source", "ffff", k_no_types },
    { "set_destination", "ii", k_no_types },
};
static const struct wl_interface wp_viewport_interface = {
    "wp_viewport", 1, 3, viewport_requests, 0, NULL
};

/* wp_cursor_shape_v1. */
static const struct wl_message cursor_mgr_requests[] = {
    { "destroy", "", k_no_types },
    { "get_pointer", "no", k_no_types },
    { "get_tablet_tool_v2", "no", k_no_types },
};
static const struct wl_interface wp_cursor_shape_manager_v1_interface = {
    "wp_cursor_shape_manager_v1", 2, 3, cursor_mgr_requests, 0, NULL
};
static const struct wl_message cursor_dev_requests[] = {
    { "destroy", "", k_no_types },
    { "set_shape", "uu", k_no_types },
};
static const struct wl_interface wp_cursor_shape_device_v1_interface = {
    "wp_cursor_shape_device_v1", 2, 2, cursor_dev_requests, 0, NULL
};

#define WL_MARSHAL_FLAG_DESTROY 1u

#define WL_DISPLAY_GET_REGISTRY 1u
#define WL_REGISTRY_BIND        0u
#define WL_COMPOSITOR_CREATE_SURFACE 0u
#define WL_SURFACE_DESTROY     0u
#define WL_SURFACE_ATTACH      1u
#define WL_SURFACE_DAMAGE      2u
#define WL_SURFACE_COMMIT      6u
#define WL_SURFACE_SET_BUFFER_SCALE 8u
#define WL_SURFACE_DAMAGE_BUFFER 9u
#define WL_SHM_CREATE_POOL     0u
#define WL_SHM_POOL_CREATE_BUFFER 0u
#define WL_SHM_POOL_DESTROY    1u
#define WL_BUFFER_DESTROY      0u
#define WL_SEAT_GET_POINTER    0u
#define WL_SEAT_GET_KEYBOARD   1u
#define WL_SEAT_RELEASE        3u
#define WL_POINTER_RELEASE     1u
#define WL_POINTER_SET_CURSOR  0u
#define WL_KEYBOARD_RELEASE    0u
#define WL_POINTER_AXIS_VERTICAL_SCROLL 0u
#define WL_POINTER_AXIS_HORIZONTAL_SCROLL 1u
#define WL_SEAT_CAPABILITY_POINTER 1u
#define WL_SEAT_CAPABILITY_KEYBOARD 2u
#define WL_SHM_FORMAT_ARGB8888 0u

#define XDG_WM_BASE_DESTROY          0u
#define XDG_WM_BASE_GET_XDG_SURFACE  2u
#define XDG_WM_BASE_PONG             3u
#define XDG_SURFACE_DESTROY          0u
#define XDG_SURFACE_GET_TOPLEVEL     1u
#define XDG_SURFACE_ACK_CONFIGURE    4u
#define XDG_TOPLEVEL_DESTROY         0u
#define XDG_TOPLEVEL_SET_TITLE       2u
#define XDG_TOPLEVEL_SET_APP_ID      3u
#define ZXDG_DECORATION_MANAGER_DESTROY 0u
#define ZXDG_DECORATION_MANAGER_GET_TOPLEVEL_DECORATION 1u
#define ZXDG_TOPLEVEL_DECORATION_DESTROY 0u
#define ZXDG_TOPLEVEL_DECORATION_SET_MODE 1u
#define ZXDG_TOPLEVEL_DECORATION_MODE_SERVER_SIDE 2u

#define FRAC_MGR_DESTROY 0u
#define FRAC_MGR_GET_FRACTIONAL_SCALE 1u
#define FRAC_DESTROY 0u
#define VIEWPORTER_DESTROY 0u
#define VIEWPORTER_GET_VIEWPORT 1u
#define VIEWPORT_DESTROY 0u
#define VIEWPORT_SET_DESTINATION 2u
#define CURSOR_MGR_DESTROY 0u
#define CURSOR_MGR_GET_POINTER 1u
#define CURSOR_DEV_DESTROY 0u
#define CURSOR_DEV_SET_SHAPE 1u
#define DATA_MGR_CREATE_SOURCE 0u
#define DATA_MGR_GET_DEVICE 1u
#define DATA_SOURCE_OFFER 0u
#define DATA_SOURCE_DESTROY 1u
#define DATA_DEVICE_SET_SELECTION 1u
#define DATA_DEVICE_RELEASE 2u
#define DATA_OFFER_RECEIVE 1u
#define DATA_OFFER_DESTROY 2u

/* -------------------------------------------------------------------------- */
/* Wayland / xkbcommon / FreeType function tables                             */
/* -------------------------------------------------------------------------- */

typedef struct WlApi {
    struct wl_display *(*display_connect)(const char *name);
    void (*display_disconnect)(struct wl_display *display);
    int (*display_get_fd)(struct wl_display *display);
    int (*display_flush)(struct wl_display *display);
    int (*display_dispatch_pending)(struct wl_display *display);
    int (*display_prepare_read)(struct wl_display *display);
    int (*display_read_events)(struct wl_display *display);
    void (*display_cancel_read)(struct wl_display *display);
    int (*display_roundtrip)(struct wl_display *display);
    int (*display_get_error)(struct wl_display *display);
    struct wl_proxy *(*proxy_marshal_flags)(struct wl_proxy *proxy, uint32_t opcode,
                                            const struct wl_interface *interface,
                                            uint32_t version, uint32_t flags, ...);
    int (*proxy_add_listener)(struct wl_proxy *proxy, const void *listener, void *data);
    uint32_t (*proxy_get_version)(struct wl_proxy *proxy);
    void (*proxy_destroy)(struct wl_proxy *proxy);
} WlApi;

typedef struct XkbApi {
    struct xkb_context *(*context_new)(int flags);
    void (*context_unref)(struct xkb_context *context);
    struct xkb_keymap *(*keymap_new_from_string)(struct xkb_context *context,
                                                 const char *string, int format, int flags);
    void (*keymap_unref)(struct xkb_keymap *keymap);
    struct xkb_state *(*state_new)(struct xkb_keymap *keymap);
    void (*state_unref)(struct xkb_state *state);
    int (*state_update_mask)(struct xkb_state *state, uint32_t depressed, uint32_t latched,
                             uint32_t locked, uint32_t depressed_layout,
                             uint32_t latched_layout, uint32_t locked_layout);
    uint32_t (*state_key_get_one_sym)(struct xkb_state *state, uint32_t keycode);
    uint32_t (*state_key_get_utf32)(struct xkb_state *state, uint32_t keycode);
    int (*state_mod_name_is_active)(struct xkb_state *state, const char *name, int type);
    uint32_t (*keysym_to_utf32)(uint32_t keysym);
    /* Optional compose support (dead keys). */
    void *compose_table_new_from_locale;
    void (*compose_table_unref)(void *table);
    void *(*compose_state_new)(void *table, int flags);
    void (*compose_state_unref)(void *state);
    int (*compose_state_feed)(void *state, uint32_t keysym);
    void (*compose_state_reset)(void *state);
    int (*compose_state_get_status)(void *state);
    int (*compose_state_get_utf8)(void *state, char *buffer, size_t size);
} XkbApi;

typedef struct FtApi {
    int (*init_freetype)(void **library);
    int (*done_freetype)(void *library);
    int (*new_face)(void *library, const char *filepathname, long face_index, void **aface);
    int (*done_face)(void *face);
    int (*set_char_size)(void *face, long char_width, long char_height,
                         unsigned int horz_resolution, unsigned int vert_resolution);
    unsigned int (*get_char_index)(void *face, unsigned long charcode);
    int (*load_glyph)(void *face, unsigned int glyph_index, int32_t load_flags);
    int (*get_kerning)(void *face, unsigned int left, unsigned int right,
                       unsigned int mode, long *out_vec);
} FtApi;

/* -------------------------------------------------------------------------- */
/* Font / glyph cache state                                                   */
/* -------------------------------------------------------------------------- */

#define ML_EVENT_CAP    512u
#define ML_CLIP_DEPTH   64
#define ML_GLYPH_CAP    1024u
#define ML_GLYPH_ARENA  (512u * 1024u)
#define ML_FACE_COUNT   4u
#define ML_SYM_FACES    4u
#define ML_TOTAL_FACES  (ML_FACE_COUNT + ML_SYM_FACES)
#define ML_MAX_DIM      8192u
#define ML_BUF_SLOTS    2

typedef struct MlRect {
    int32_t x, y, w, h;
} MlRect;

typedef struct MlGlyph {
    uint32_t cp;
    uint32_t size_q;
    uint32_t off;
    uint32_t gid;
    int32_t  advance_fx;
    int16_t  w, h;
    int16_t  left, top;
    uint16_t len;
    uint8_t  face;
    uint8_t  src;
    uint8_t  fb;
    uint8_t  valid;
} MlGlyph;

typedef struct ShmBuf {
    struct wl_buffer *buffer;
    void *map;
    size_t size;
    uint32_t phys_w, phys_h;
    int busy;
} ShmBuf;

/* Prefix of FT_FaceRec / FT_GlyphSlotRec / FT_SizeRec (LP64 layout). */
typedef struct MlFTGeneric {
    void *data;
    void (*finalizer)(void *);
} MlFTGeneric;

typedef struct MlFTFacePrefix {
    long num_faces;
    long face_index;
    long face_flags;
    long style_flags;
    long num_glyphs;
    char *family_name;
    char *style_name;
    int num_fixed_sizes;
    void *available_sizes;
    int num_charmaps;
    void *charmaps;
    MlFTGeneric generic;
    long bbox[4];
    unsigned short units_per_EM;
    short ascender;
    short descender;
    short height;
    short max_advance_width;
    short max_advance_height;
    short underline_position;
    short underline_thickness;
    void *glyph;
    void *size;
    void *charmap;
} MlFTFacePrefix;

typedef struct MlFTSizeMetrics {
    unsigned short x_ppem;
    unsigned short y_ppem;
    long x_scale;
    long y_scale;
    long ascender;
    long descender;
    long height;
    long max_advance;
} MlFTSizeMetrics;

typedef struct MlFTSizePrefix {
    void *face;
    MlFTGeneric generic;
    MlFTSizeMetrics metrics;
} MlFTSizePrefix;

typedef struct MlFTBitmap {
    unsigned int rows;
    unsigned int width;
    int pitch;
    unsigned char *buffer;
    unsigned short num_grays;
    unsigned char pixel_mode;
    unsigned char palette_mode;
    void *palette;
} MlFTBitmap;

typedef struct MlFTAdvance {
    long x, y;
} MlFTAdvance;

typedef struct MlFTGlyphSlotPrefix {
    void *library;
    void *face;
    void *next;
    unsigned int glyph_index;
    MlFTGeneric generic;
    long metrics[8];
    long linear_hori_advance;
    long linear_vert_advance;
    MlFTAdvance advance;
    unsigned int format;
    MlFTBitmap bitmap;
    int bitmap_left;
    int bitmap_top;
} MlFTGlyphSlotPrefix;

typedef struct MlHost {
    /* Loaded libraries and resolved symbols. */
    void *wl_lib;
    WlApi wl;
    const struct wl_interface *if_compositor;
    const struct wl_interface *if_surface;
    const struct wl_interface *if_registry;
    const struct wl_interface *if_shm;
    const struct wl_interface *if_shm_pool;
    const struct wl_interface *if_buffer;
    const struct wl_interface *if_seat;
    const struct wl_interface *if_pointer;
    const struct wl_interface *if_keyboard;
    const struct wl_interface *if_output;
    const struct wl_interface *if_data_device_manager;
    const struct wl_interface *if_data_device;
    const struct wl_interface *if_data_offer;
    const struct wl_interface *if_data_source;

    void *xkb_lib;
    XkbApi xkb;
    struct xkb_context *xkb_ctx;
    struct xkb_keymap *xkb_map;
    struct xkb_state *xkb_state;
    void *compose_table;
    void *compose_state;

    void *ft_lib;
    FtApi ft;
    void *ft_library;
    void *faces[ML_TOTAL_FACES];
    char face_path[ML_TOTAL_FACES][512];
    int fonts_tried;

    /* Wayland proxies. */
    struct wl_display *dpy;
    struct wl_registry *registry;
    struct wl_compositor *comp;
    struct wl_shm *shm;
    struct wl_seat *seat;
    struct xdg_wm_base *wm_base;
    struct zxdg_decoration_manager_v1 *deco_mgr;
    struct wl_surface *surface;
    struct xdg_surface *xdg_surf;
    struct xdg_toplevel *xdg_top;
    struct zxdg_toplevel_decoration_v1 *deco;
    struct wl_pointer *ptr;
    struct wl_keyboard *kbd;
    struct wl_output *output;
    struct wp_fractional_scale_manager_v1 *frac_mgr;
    struct wp_fractional_scale_v1 *frac;
    struct wp_viewporter *viewporter;
    struct wp_viewport *viewport;
    struct wp_cursor_shape_manager_v1 *cursor_mgr;
    struct wp_cursor_shape_device_v1 *cursor_dev;
    struct wl_data_device_manager *data_mgr;
    struct wl_data_device *data_dev;
    struct wl_data_offer *sel_offer;
    struct wl_data_source *data_source;

    /* Double-buffered wl_shm swapchain. */
    ShmBuf bufs[ML_BUF_SLOTS];
    int cur_buf;
    int frame_active;
    uint32_t phys_w, phys_h;
    uint32_t *pixels;
    uint32_t bw, bh;

    uint32_t w, h;
    uint32_t scale120;
    uint32_t output_scale;
    uint32_t fb_scale;
    int have_output_scale;
    int have_fb_scale;
    int frac_active;
    int configured;
    int ready;
    int dead;
    char title[256];

    /* Pointer / keyboard state. */
    int32_t ptr_x, ptr_y;
    int ptr_valid;
    uint32_t ptr_enter_serial;
    uint32_t input_serial;
    uint32_t cursor_shape;
    int has_focus;
    double axis_acc_x, axis_acc_y;
    double axis_pending_x, axis_pending_y;
    int axis_v120_seen[2];

    /* Key repeat state. */
    int32_t repeat_rate;
    int32_t repeat_delay_ms;
    int repeat_active;
    uint32_t repeat_key;
    uint32_t repeat_kind;
    uint32_t repeat_mods;
    int32_t repeat_a;
    uint64_t repeat_next_ns;
    uint64_t repeat_interval_ns;

    /* Clipboard payload we own and serve on wl_data_source.send. */
    uint8_t *clip_data;
    size_t clip_len;

    /* Event queue. */
    MlEvent q[ML_EVENT_CAP];
    uint32_t q_count;

    /* Clip stack (logical overflow counter keeps push/pop balanced). */
    MlRect clips[ML_CLIP_DEPTH];
    int clip_depth;
    uint32_t clip_overflow;

    /* Font glyph cache. */
    MlGlyph glyphs[ML_GLYPH_CAP];
    uint32_t glyph_count;
    uint8_t *arena;
    uint32_t arena_used;
} MlHost;

/* -------------------------------------------------------------------------- */
/* Listener layouts                                                           */
/* -------------------------------------------------------------------------- */

struct wl_registry_listener {
    void (*global)(void *data, struct wl_registry *registry, uint32_t name,
                   const char *interface, uint32_t version);
    void (*global_remove)(void *data, struct wl_registry *registry, uint32_t name);
};

struct wl_surface_listener {
    void (*enter)(void *data, struct wl_surface *surface, struct wl_output *output);
    void (*leave)(void *data, struct wl_surface *surface, struct wl_output *output);
    void (*preferred_buffer_scale)(void *data, struct wl_surface *surface, int32_t factor);
    void (*preferred_buffer_transform)(void *data, struct wl_surface *surface, uint32_t transform);
};

struct wl_shm_listener {
    void (*format)(void *data, struct wl_shm *shm, uint32_t format);
};

struct wl_buffer_listener {
    void (*release)(void *data, struct wl_buffer *buffer);
};

struct wl_seat_listener {
    void (*capabilities)(void *data, struct wl_seat *seat, uint32_t capabilities);
    void (*name)(void *data, struct wl_seat *seat, const char *name);
};

struct wl_output_listener {
    void (*geometry)(void *data, struct wl_output *output, int32_t x, int32_t y,
                     int32_t physical_width, int32_t physical_height, int32_t subpixel,
                     const char *make, const char *model, int32_t transform);
    void (*mode)(void *data, struct wl_output *output, uint32_t flags, int32_t width,
                 int32_t height, int32_t refresh);
    void (*done)(void *data, struct wl_output *output);
    void (*scale)(void *data, struct wl_output *output, int32_t factor);
};

struct wl_pointer_listener {
    void (*enter)(void *data, struct wl_pointer *pointer, uint32_t serial,
                  struct wl_surface *surface, int32_t sx, int32_t sy);
    void (*leave)(void *data, struct wl_pointer *pointer, uint32_t serial,
                  struct wl_surface *surface);
    void (*motion)(void *data, struct wl_pointer *pointer, uint32_t time_ms,
                   int32_t sx, int32_t sy);
    void (*button)(void *data, struct wl_pointer *pointer, uint32_t serial,
                   uint32_t time_ms, uint32_t button, uint32_t state);
    void (*axis)(void *data, struct wl_pointer *pointer, uint32_t time_ms,
                 uint32_t axis, int32_t value);
    void (*frame)(void *data, struct wl_pointer *pointer);
    void (*axis_source)(void *data, struct wl_pointer *pointer, uint32_t axis_source);
    void (*axis_stop)(void *data, struct wl_pointer *pointer, uint32_t time_ms, uint32_t axis);
    void (*axis_discrete)(void *data, struct wl_pointer *pointer, uint32_t axis, int32_t discrete);
    void (*axis_value120)(void *data, struct wl_pointer *pointer, uint32_t axis, int32_t value120);
    void (*axis_relative_direction)(void *data, struct wl_pointer *pointer, uint32_t axis,
                                    uint32_t direction);
};

struct wl_keyboard_listener {
    void (*keymap)(void *data, struct wl_keyboard *keyboard, uint32_t format,
                   int32_t fd, uint32_t size);
    void (*enter)(void *data, struct wl_keyboard *keyboard, uint32_t serial,
                  struct wl_surface *surface, struct wl_array *keys);
    void (*leave)(void *data, struct wl_keyboard *keyboard, uint32_t serial,
                  struct wl_surface *surface);
    void (*key)(void *data, struct wl_keyboard *keyboard, uint32_t serial,
                uint32_t time_ms, uint32_t key, uint32_t state);
    void (*modifiers)(void *data, struct wl_keyboard *keyboard, uint32_t serial,
                      uint32_t depressed, uint32_t latched, uint32_t locked, uint32_t group);
    void (*repeat_info)(void *data, struct wl_keyboard *keyboard, int32_t rate, int32_t delay);
};

struct xdg_wm_base_listener {
    void (*ping)(void *data, struct xdg_wm_base *wm_base, uint32_t serial);
};

struct xdg_surface_listener {
    void (*configure)(void *data, struct xdg_surface *xdg_surface, uint32_t serial);
};

struct xdg_toplevel_listener {
    void (*configure)(void *data, struct xdg_toplevel *toplevel, int32_t width,
                      int32_t height, struct wl_array *states);
    void (*close)(void *data, struct xdg_toplevel *toplevel);
    void (*configure_bounds)(void *data, struct xdg_toplevel *toplevel,
                             int32_t width, int32_t height);
    void (*wm_capabilities)(void *data, struct xdg_toplevel *toplevel,
                            struct wl_array *capabilities);
};

struct zxdg_toplevel_decoration_v1_listener {
    void (*configure)(void *data, struct zxdg_toplevel_decoration_v1 *decoration, uint32_t mode);
};

struct wp_fractional_scale_v1_listener {
    void (*preferred_scale)(void *data, struct wp_fractional_scale_v1 *fs, uint32_t scale);
};

/* -------------------------------------------------------------------------- */
/* Small helpers                                                              */
/* -------------------------------------------------------------------------- */

static int load_fn(void *lib, const char *name, void *out, size_t out_size) {
    void *sym = dlsym(lib, name);
    if (!sym || out_size != sizeof(sym)) return 0;
    memcpy(out, &sym, sizeof(sym));
    return 1;
}

static uint32_t min_u32(uint32_t a, uint32_t b) {
    return a < b ? a : b;
}

static uint32_t clamp_dim(uint32_t v, uint32_t fallback) {
    if (v == 0u) v = fallback;
    if (v > ML_MAX_DIM) v = ML_MAX_DIM;
    if (v < 1u) v = 1u;
    return v;
}

static uint64_t now_ns(void) {
    struct timespec ts;
    clock_gettime(CLOCK_MONOTONIC, &ts);
    return (uint64_t)ts.tv_sec * 1000000000ull + (uint64_t)ts.tv_nsec;
}

uint64_t ml_host_now_ms(void) {
    return now_ns() / 1000000ull;
}

static void push_event(MlHost *h, uint32_t kind, uint32_t mods, int32_t a, int32_t b) {
    if (!h) return;
    /* Coalesce consecutive pointer motion and scroll events. */
    if (h->q_count > 0u && (kind == 5u || kind == 6u)) {
        MlEvent *tail = &h->q[h->q_count - 1u];
        if (tail->kind == kind) {
            if (kind == 5u) {
                tail->mods = mods;
                tail->a = a;
                tail->b = b;
            } else {
                int64_t sx = (int64_t)tail->a + (int64_t)a;
                int64_t sy = (int64_t)tail->b + (int64_t)b;
                if (sx > 32767) sx = 32767;
                if (sx < -32767) sx = -32767;
                if (sy > 32767) sy = 32767;
                if (sy < -32767) sy = -32767;
                tail->a = (int32_t)sx;
                tail->b = (int32_t)sy;
            }
            return;
        }
    }
    if (h->q_count >= ML_EVENT_CAP) {
        /* Never drop input keys: evict the oldest motion/scroll event. */
        for (uint32_t i = 0; i < h->q_count; i++) {
            if (h->q[i].kind == 5u || h->q[i].kind == 6u) {
                memmove(&h->q[i], &h->q[i + 1u],
                        (size_t)(h->q_count - i - 1u) * sizeof(MlEvent));
                h->q_count--;
                break;
            }
        }
        if (h->q_count >= ML_EVENT_CAP) {
            /* Still full: evict the oldest event for high-priority input. */
            if (kind == 7u || kind == 8u || kind == 2u || kind == 1u || kind == 3u || kind == 4u) {
                memmove(&h->q[0], &h->q[1],
                        (size_t)(h->q_count - 1u) * sizeof(MlEvent));
                h->q_count--;
            } else {
                return;
            }
        }
    }
    MlEvent *ev = &h->q[h->q_count++];
    ev->kind = kind;
    ev->mods = mods;
    ev->a = a;
    ev->b = b;
}

static struct wl_proxy *proxy_marshal(MlHost *h, struct wl_proxy *proxy, uint32_t opcode) {
    uint32_t ver = h->wl.proxy_get_version(proxy);
    return h->wl.proxy_marshal_flags(proxy, opcode, NULL, ver, 0u);
}

static void proxy_destroy_req(MlHost *h, struct wl_proxy *proxy, uint32_t opcode) {
    if (!proxy) return;
    uint32_t ver = h->wl.proxy_get_version(proxy);
    (void)h->wl.proxy_marshal_flags(proxy, opcode, NULL, ver, WL_MARSHAL_FLAG_DESTROY);
}

static struct wl_proxy *new_proxy(MlHost *h, struct wl_proxy *parent, uint32_t opcode,
                                  const struct wl_interface *iface) {
    uint32_t ver = h->wl.proxy_get_version(parent);
    return h->wl.proxy_marshal_flags(parent, opcode, iface, ver, 0u, NULL);
}

/* -------------------------------------------------------------------------- */
/* Event pumping / buffer management                                          */
/* -------------------------------------------------------------------------- */

static int flush_or_wait(MlHost *h, int wait_ms) {
    if (!h || !h->dpy || h->dead) return 0;
    while (h->wl.display_flush(h->dpy) < 0) {
        if (errno != EAGAIN) {
            h->dead = 1;
            return 0;
        }
        if (wait_ms <= 0) return 1;
        struct pollfd pfd;
        pfd.fd = h->wl.display_get_fd(h->dpy);
        pfd.events = POLLOUT;
        pfd.revents = 0;
        int r = poll(&pfd, 1, wait_ms);
        if (r <= 0) return 1;
        if (pfd.revents & (POLLERR | POLLHUP | POLLNVAL)) {
            h->dead = 1;
            return 0;
        }
        wait_ms = 0;
    }
    return 1;
}

/* One bounded poll iteration; returns number of queued events. */
static uint32_t pump_once(MlHost *h, int timeout_ms, int skip_poll_if_queued) {
    if (!h || !h->dpy || h->dead) return 0;
    if (h->wl.display_dispatch_pending(h->dpy) < 0) {
        h->dead = 1;
        return h->q_count;
    }

    int flush_needed = 0;
    if (h->wl.display_flush(h->dpy) < 0) {
        if (errno == EAGAIN) flush_needed = 1;
        else {
            h->dead = 1;
            return h->q_count;
        }
    }

    if (skip_poll_if_queued && h->q_count > 0u) return h->q_count;
    if (timeout_ms < -1) timeout_ms = -1;
    if (h->wl.display_prepare_read(h->dpy) < 0) {
        if (h->wl.display_dispatch_pending(h->dpy) < 0) h->dead = 1;
        if (h->wl.display_flush(h->dpy) < 0 && errno != EAGAIN) h->dead = 1;
        return h->q_count;
    }

    struct pollfd pfd;
    pfd.fd = h->wl.display_get_fd(h->dpy);
    pfd.events = (short)(POLLIN | (flush_needed ? POLLOUT : 0));
    pfd.revents = 0;
    int r = poll(&pfd, 1, timeout_ms);
    if (r > 0) {
        if (pfd.revents & POLLIN) {
            if (h->wl.display_read_events(h->dpy) < 0) h->dead = 1;
        } else {
            h->wl.display_cancel_read(h->dpy);
        }
        if (pfd.revents & POLLOUT) {
            if (h->wl.display_flush(h->dpy) < 0 && errno != EAGAIN) h->dead = 1;
        }
        if (pfd.revents & (POLLERR | POLLHUP | POLLNVAL)) h->dead = 1;
    } else {
        h->wl.display_cancel_read(h->dpy);
    }

    if (!h->dead) {
        if (h->wl.display_dispatch_pending(h->dpy) < 0) h->dead = 1;
        if (h->wl.display_flush(h->dpy) < 0 && errno != EAGAIN) h->dead = 1;
    }
    return h->q_count;
}

static const struct wl_buffer_listener k_buffer_listener;

static int create_buffer_resources(MlHost *h, uint32_t w, uint32_t hgt,
                                   struct wl_buffer **out_buffer, void **out_map,
                                   size_t *out_size) {
    size_t stride = (size_t)w * 4u;
    size_t size = stride * (size_t)hgt;
    if (size == 0u || size > (size_t)INT32_MAX) return 0;

    long fd = syscall(SYS_memfd_create, "marklight-shm", 1);
    if (fd < 0) return 0;
    if (syscall(SYS_ftruncate, (int)fd, (long)size) != 0) {
        close((int)fd);
        return 0;
    }
    void *map = mmap(NULL, size, PROT_READ | PROT_WRITE, MAP_SHARED, (int)fd, 0);
    if (map == MAP_FAILED) {
        close((int)fd);
        return 0;
    }

    struct wl_proxy *pool = h->wl.proxy_marshal_flags(
        (struct wl_proxy *)h->shm, WL_SHM_CREATE_POOL, h->if_shm_pool,
        h->wl.proxy_get_version((struct wl_proxy *)h->shm), 0u,
        NULL, (int32_t)fd, (int32_t)size);
    if (!pool) {
        munmap(map, size);
        close((int)fd);
        return 0;
    }

    struct wl_buffer *buf = (struct wl_buffer *)h->wl.proxy_marshal_flags(
        pool, WL_SHM_POOL_CREATE_BUFFER, h->if_buffer,
        h->wl.proxy_get_version(pool), 0u,
        NULL, 0, (int32_t)w, (int32_t)hgt, (int32_t)stride, WL_SHM_FORMAT_ARGB8888);
    close((int)fd);

    /* Pool object can go away once the buffer exists. */
    proxy_destroy_req(h, pool, WL_SHM_POOL_DESTROY);

    if (!buf) {
        munmap(map, size);
        return 0;
    }

    *out_buffer = buf;
    *out_map = map;
    *out_size = size;
    return 1;
}

static void destroy_slot(MlHost *h, int slot) {
    if (!h || slot < 0 || slot >= ML_BUF_SLOTS) return;
    ShmBuf *b = &h->bufs[slot];
    if (b->buffer) {
        proxy_destroy_req(h, (struct wl_proxy *)b->buffer, WL_BUFFER_DESTROY);
        b->buffer = NULL;
    }
    if (b->map) {
        munmap(b->map, b->size);
        b->map = NULL;
    }
    b->size = 0;
    b->phys_w = 0;
    b->phys_h = 0;
    b->busy = 0;
}

static void buffer_release(void *data, struct wl_buffer *buffer) {
    MlHost *h = (MlHost *)data;
    if (!h || !buffer) return;
    for (int i = 0; i < ML_BUF_SLOTS; i++) {
        if (h->bufs[i].buffer == buffer) {
            h->bufs[i].busy = 0;
            return;
        }
    }
}

static const struct wl_buffer_listener k_buffer_listener = {
    .release = buffer_release,
};

static int any_slot_free(MlHost *h) {
    for (int i = 0; i < ML_BUF_SLOTS; i++) {
        if (!h->bufs[i].busy) return 1;
    }
    return 0;
}

static void wait_slot_release(MlHost *h, int max_ms) {
    if (!h || any_slot_free(h)) return;
    int budget = max_ms > 0 ? max_ms : 0;
    while (!any_slot_free(h) && budget > 0 && !h->dead) {
        int slice = budget < 4 ? budget : 4;
        (void)pump_once(h, slice, 0);
        budget -= slice;
    }
}

static void compute_phys(MlHost *h, uint32_t *out_w, uint32_t *out_h) {
    double s = (double)(h->scale120 ? h->scale120 : 120u) / 120.0;
    long pw = lround((double)h->w * s);
    long ph = lround((double)h->h * s);
    if (pw < 1) pw = 1;
    if (ph < 1) ph = 1;
    if (pw > (long)ML_MAX_DIM) pw = ML_MAX_DIM;
    if (ph > (long)ML_MAX_DIM) ph = ML_MAX_DIM;
    *out_w = (uint32_t)pw;
    *out_h = (uint32_t)ph;
}

/* Pick a non-busy swapchain slot matching the physical size (allocate/resize
   if needed). Never touches a compositor-busy buffer. Returns -1 if none can
   be acquired within a short wait. */
static int acquire_frame_slot(MlHost *h) {
    if (!h || !h->shm || h->dead) return -1;
    uint32_t pw = 0, ph = 0;
    compute_phys(h, &pw, &ph);
    if (pw == 0u || ph == 0u) return -1;

    for (int pass = 0; pass < 2; pass++) {
        for (int i = 0; i < ML_BUF_SLOTS; i++) {
            ShmBuf *b = &h->bufs[i];
            if (b->busy) continue;
            if (b->buffer && b->map && b->phys_w == pw && b->phys_h == ph) return i;
        }
        for (int i = 0; i < ML_BUF_SLOTS; i++) {
            ShmBuf *b = &h->bufs[i];
            if (b->busy) continue;
            destroy_slot(h, i);
            struct wl_buffer *nb = NULL;
            void *nmap = NULL;
            size_t nsize = 0;
            if (!create_buffer_resources(h, pw, ph, &nb, &nmap, &nsize)) return -1;
            if (h->wl.proxy_add_listener((struct wl_proxy *)nb, &k_buffer_listener, h) < 0) {
                proxy_destroy_req(h, (struct wl_proxy *)nb, WL_BUFFER_DESTROY);
                munmap(nmap, nsize);
                return -1;
            }
            b->buffer = nb;
            b->map = nmap;
            b->size = nsize;
            b->phys_w = pw;
            b->phys_h = ph;
            b->busy = 0;
            return i;
        }
        if (pass == 0) wait_slot_release(h, 8);
    }
    return -1;
}

/* -------------------------------------------------------------------------- */
/* Gamma-correct blending                                                     */
/* -------------------------------------------------------------------------- */

static int g_lut_ready = 0;
static uint16_t g_srgb_to_lin[256];
static uint8_t g_lin_to_srgb[4096];

static void ensure_gamma_lut(void) {
    if (g_lut_ready) return;
    for (int i = 0; i < 256; i++) {
        double c = (double)i / 255.0;
        double l = c <= 0.04045 ? c / 12.92 : pow((c + 0.055) / 1.055, 2.4);
        long v = lround(l * 4095.0);
        if (v < 0) v = 0;
        if (v > 4095) v = 4095;
        g_srgb_to_lin[i] = (uint16_t)v;
    }
    for (int i = 0; i < 4096; i++) {
        double l = (double)i / 4095.0;
        double s = l <= 0.0031308 ? l * 12.92 : 1.055 * pow(l, 1.0 / 2.4) - 0.055;
        long v = lround(s * 255.0);
        if (v < 0) v = 0;
        if (v > 255) v = 255;
        g_lin_to_srgb[i] = (uint8_t)v;
    }
    g_lut_ready = 1;
}

/* Blend a straight-alpha source color over a premultiplied ARGB destination
   in linear light, storing the result premultiplied. */
static inline uint32_t blend_pixel(uint32_t dst, uint32_t sr, uint32_t sg, uint32_t sb,
                                   uint32_t sa) {
    if (sa == 0u) return dst;
    uint32_t da = dst >> 24;
    if (sa >= 255u && da >= 255u)
        return 0xFF000000u | (sr << 16) | (sg << 8) | sb;
    if (da == 0u) {
        return (sa << 24) | (((sr * sa + 127u) / 255u) << 16) |
               (((sg * sa + 127u) / 255u) << 8) | ((sb * sa + 127u) / 255u);
    }
    ensure_gamma_lut();
    uint32_t inv = 255u - sa;
    uint32_t out_a = sa + (da * inv + 127u) / 255u;
    if (out_a == 0u) return 0u;
    uint32_t dr = (dst >> 16) & 255u;
    uint32_t dg = (dst >> 8) & 255u;
    uint32_t db = dst & 255u;
    uint32_t drs = (dr * 255u + da / 2u) / da;
    uint32_t dgs = (dg * 255u + da / 2u) / da;
    uint32_t dbs = (db * 255u + da / 2u) / da;
    if (drs > 255u) drs = 255u;
    if (dgs > 255u) dgs = 255u;
    if (dbs > 255u) dbs = 255u;

    uint32_t lr = ((uint32_t)g_srgb_to_lin[sr] * sa +
                   ((uint32_t)g_srgb_to_lin[drs] * da * inv + 127u) / 255u) / out_a;
    uint32_t lg = ((uint32_t)g_srgb_to_lin[sg] * sa +
                   ((uint32_t)g_srgb_to_lin[dgs] * da * inv + 127u) / 255u) / out_a;
    uint32_t lb = ((uint32_t)g_srgb_to_lin[sb] * sa +
                   ((uint32_t)g_srgb_to_lin[dbs] * da * inv + 127u) / 255u) / out_a;
    if (lr > 4095u) lr = 4095u;
    if (lg > 4095u) lg = 4095u;
    if (lb > 4095u) lb = 4095u;
    uint32_t er = g_lin_to_srgb[lr];
    uint32_t eg = g_lin_to_srgb[lg];
    uint32_t eb = g_lin_to_srgb[lb];
    uint32_t orp = (er * out_a + 127u) / 255u;
    uint32_t ogp = (eg * out_a + 127u) / 255u;
    uint32_t obp = (eb * out_a + 127u) / 255u;
    return (out_a << 24) | (orp << 16) | (ogp << 8) | obp;
}

static MlRect clip_current(MlHost *h) {
    if (!h || h->clip_depth <= 0) {
        MlRect r = { 0, 0, 0, 0 };
        return r;
    }
    return h->clips[h->clip_depth - 1];
}

/* -------------------------------------------------------------------------- */
/* SDF rasterization                                                          */
/* -------------------------------------------------------------------------- */

static inline double rounded_rect_cov(double px, double py, double x0, double y0,
                                      double x1, double y1, double r) {
    double hw = (x1 - x0) * 0.5;
    double hh = (y1 - y0) * 0.5;
    if (hw <= 0.0 || hh <= 0.0) return 0.0;
    double cx = (x0 + x1) * 0.5;
    double cy = (y0 + y1) * 0.5;
    if (r < 0.0) r = 0.0;
    double mr = hw < hh ? hw : hh;
    if (r > mr) r = mr;
    double sx = fabs(px - cx);
    double sy = fabs(py - cy);
    double qx = sx - hw + r;
    double qy = sy - hh + r;
    double ox = qx > 0.0 ? qx : 0.0;
    double oy = qy > 0.0 ? qy : 0.0;
    double mn = qx > qy ? qx : qy;
    double mnc = mn < 0.0 ? mn : 0.0;
    double dist = sqrt(ox * ox + oy * oy) + mnc - r;
    double cov = 0.5 - dist;
    if (cov <= 0.0) return 0.0;
    if (cov >= 1.0) return 1.0;
    return cov;
}

static void fill_rounded_sdf(MlHost *h, double x0, double y0, double x1, double y1,
                             double radius, uint32_t argb) {
    if (!h || !h->pixels) return;
    uint32_t ca = argb >> 24;
    if (ca == 0u) return;
    MlRect clip = clip_current(h);
    if (clip.w <= 0 || clip.h <= 0) return;
    if (x1 <= x0 || y1 <= y0) return;
    int32_t bx0 = (int32_t)floor(x0) - 1;
    int32_t by0 = (int32_t)floor(y0) - 1;
    int32_t bx1 = (int32_t)ceil(x1) + 1;
    int32_t by1 = (int32_t)ceil(y1) + 1;
    if (bx0 < clip.x) bx0 = clip.x;
    if (by0 < clip.y) by0 = clip.y;
    if (bx1 > clip.x + clip.w - 1) bx1 = clip.x + clip.w - 1;
    if (by1 > clip.y + clip.h - 1) by1 = clip.y + clip.h - 1;
    if (bx0 < 0) bx0 = 0;
    if (by0 < 0) by0 = 0;
    if (bx1 >= (int32_t)h->bw) bx1 = (int32_t)h->bw - 1;
    if (by1 >= (int32_t)h->bh) by1 = (int32_t)h->bh - 1;
    if (bx0 > bx1 || by0 > by1) return;
    uint32_t sr = (argb >> 16) & 255u;
    uint32_t sg = (argb >> 8) & 255u;
    uint32_t sb = argb & 255u;
    for (int32_t py = by0; py <= by1; py++) {
        uint32_t *row = h->pixels + (size_t)py * (size_t)h->bw;
        double cy = (double)py + 0.5;
        for (int32_t px = bx0; px <= bx1; px++) {
            double cov = rounded_rect_cov((double)px + 0.5, cy, x0, y0, x1, y1, radius);
            if (cov <= 0.0) continue;
            uint32_t a = (uint32_t)lround(cov * (double)ca);
            if (a == 0u) continue;
            if (a >= 255u && ca >= 255u) row[px] = 0xFF000000u | (sr << 16) | (sg << 8) | sb;
            else row[px] = blend_pixel(row[px], sr, sg, sb, a);
        }
    }
}

static void fill_circle_sdf(MlHost *h, double cx, double cy, double r, uint32_t argb);

static void draw_line_phys(MlHost *h, double x0, double y0, double x1, double y1,
                           double radius, uint32_t argb) {
    if (!h || !h->pixels) return;
    uint32_t ca = argb >> 24;
    if (ca == 0u) return;
    if (radius < 0.25) radius = 0.25;
    MlRect clip = clip_current(h);
    if (clip.w <= 0 || clip.h <= 0) return;
    double minx = x0 < x1 ? x0 : x1;
    double maxx = x0 > x1 ? x0 : x1;
    double miny = y0 < y1 ? y0 : y1;
    double maxy = y0 > y1 ? y0 : y1;
    int32_t bx0 = (int32_t)floor(minx - radius) - 1;
    int32_t by0 = (int32_t)floor(miny - radius) - 1;
    int32_t bx1 = (int32_t)ceil(maxx + radius) + 1;
    int32_t by1 = (int32_t)ceil(maxy + radius) + 1;
    if (bx0 < clip.x) bx0 = clip.x;
    if (by0 < clip.y) by0 = clip.y;
    if (bx1 > clip.x + clip.w - 1) bx1 = clip.x + clip.w - 1;
    if (by1 > clip.y + clip.h - 1) by1 = clip.y + clip.h - 1;
    if (bx0 < 0) bx0 = 0;
    if (by0 < 0) by0 = 0;
    if (bx1 >= (int32_t)h->bw) bx1 = (int32_t)h->bw - 1;
    if (by1 >= (int32_t)h->bh) by1 = (int32_t)h->bh - 1;
    if (bx0 > bx1 || by0 > by1) return;
    double dx = x1 - x0;
    double dy = y1 - y0;
    double len2 = dx * dx + dy * dy;
    uint32_t sr = (argb >> 16) & 255u;
    uint32_t sg = (argb >> 8) & 255u;
    uint32_t sb = argb & 255u;
    for (int32_t py = by0; py <= by1; py++) {
        uint32_t *row = h->pixels + (size_t)py * (size_t)h->bw;
        double sy = (double)py + 0.5 - y0;
        for (int32_t px = bx0; px <= bx1; px++) {
            double sx = (double)px + 0.5 - x0;
            double t = 0.0;
            if (len2 > 1e-9) {
                t = (sx * dx + sy * dy) / len2;
                if (t < 0.0) t = 0.0;
                else if (t > 1.0) t = 1.0;
            }
            double qx = sx - dx * t;
            double qy = sy - dy * t;
            double dist = sqrt(qx * qx + qy * qy) - radius;
            double cov = 0.5 - dist;
            if (cov <= 0.0) continue;
            if (cov > 1.0) cov = 1.0;
            uint32_t a = (uint32_t)lround(cov * (double)ca);
            if (a == 0u) continue;
            if (a >= 255u && ca >= 255u) row[px] = 0xFF000000u | (sr << 16) | (sg << 8) | sb;
            else row[px] = blend_pixel(row[px], sr, sg, sb, a);
        }
    }
}

static void fill_circle_sdf(MlHost *h, double cx, double cy, double r, uint32_t argb) {
    if (!h || !h->pixels) return;
    uint32_t ca = argb >> 24;
    if (ca == 0u || r <= 0.0) return;
    MlRect clip = clip_current(h);
    if (clip.w <= 0 || clip.h <= 0) return;
    int32_t bx0 = (int32_t)floor(cx - r) - 1;
    int32_t by0 = (int32_t)floor(cy - r) - 1;
    int32_t bx1 = (int32_t)ceil(cx + r) + 1;
    int32_t by1 = (int32_t)ceil(cy + r) + 1;
    if (bx0 < clip.x) bx0 = clip.x;
    if (by0 < clip.y) by0 = clip.y;
    if (bx1 > clip.x + clip.w - 1) bx1 = clip.x + clip.w - 1;
    if (by1 > clip.y + clip.h - 1) by1 = clip.y + clip.h - 1;
    if (bx0 < 0) bx0 = 0;
    if (by0 < 0) by0 = 0;
    if (bx1 >= (int32_t)h->bw) bx1 = (int32_t)h->bw - 1;
    if (by1 >= (int32_t)h->bh) by1 = (int32_t)h->bh - 1;
    if (bx0 > bx1 || by0 > by1) return;
    uint32_t sr = (argb >> 16) & 255u;
    uint32_t sg = (argb >> 8) & 255u;
    uint32_t sb = argb & 255u;
    for (int32_t py = by0; py <= by1; py++) {
        uint32_t *row = h->pixels + (size_t)py * (size_t)h->bw;
        double sy = (double)py + 0.5 - cy;
        for (int32_t px = bx0; px <= bx1; px++) {
            double sx = (double)px + 0.5 - cx;
            double dist = sqrt(sx * sx + sy * sy) - r;
            double cov = 0.5 - dist;
            if (cov <= 0.0) continue;
            if (cov > 1.0) cov = 1.0;
            uint32_t a = (uint32_t)lround(cov * (double)ca);
            if (a == 0u) continue;
            if (a >= 255u && ca >= 255u) row[px] = 0xFF000000u | (sr << 16) | (sg << 8) | sb;
            else row[px] = blend_pixel(row[px], sr, sg, sb, a);
        }
    }
}

/* -------------------------------------------------------------------------- */
/* Wayland callbacks                                                          */
/* -------------------------------------------------------------------------- */

static uint32_t utf8_next_decoded(const uint8_t *s, uint64_t len, uint64_t *pos);

static void set_scale_120(MlHost *h, uint32_t new_scale) {
    if (new_scale < 60u) new_scale = 60u;
    if (new_scale > 480u) new_scale = 480u;
    if (!h || h->scale120 == new_scale) return;
    h->scale120 = new_scale;
    if (h->ready) push_event(h, 1u, 0u, (int32_t)h->w, (int32_t)h->h);
}

static void frac_preferred_scale(void *data, struct wp_fractional_scale_v1 *fs, uint32_t scale) {
    (void)fs;
    MlHost *h = (MlHost *)data;
    if (!h) return;
    h->frac_active = 1;
    set_scale_120(h, scale);
}

static const struct wp_fractional_scale_v1_listener k_frac_listener = {
    .preferred_scale = frac_preferred_scale,
};

static void output_geometry(void *data, struct wl_output *output, int32_t x, int32_t y,
                            int32_t pw, int32_t ph, int32_t subpixel, const char *make,
                            const char *model, int32_t transform) {
    (void)data; (void)output; (void)x; (void)y; (void)pw; (void)ph;
    (void)subpixel; (void)make; (void)model; (void)transform;
}

static void output_mode(void *data, struct wl_output *output, uint32_t flags,
                        int32_t width, int32_t height, int32_t refresh) {
    (void)data; (void)output; (void)flags; (void)width; (void)height; (void)refresh;
}

static void output_done(void *data, struct wl_output *output) {
    (void)data; (void)output;
}

static void output_scale(void *data, struct wl_output *output, int32_t factor) {
    (void)output;
    MlHost *h = (MlHost *)data;
    if (!h || factor <= 0) return;
    h->output_scale = (uint32_t)factor;
    h->have_output_scale = 1;
    if (!h->frac_active && !h->have_fb_scale)
        set_scale_120(h, h->output_scale * 120u);
}

static const struct wl_output_listener k_output_listener = {
    .geometry = output_geometry,
    .mode = output_mode,
    .done = output_done,
    .scale = output_scale,
};

static void shm_format(void *data, struct wl_shm *shm, uint32_t format) {
    (void)data; (void)shm; (void)format;
}

static const struct wl_shm_listener k_shm_listener = {
    .format = shm_format,
};

static void surface_enter(void *data, struct wl_surface *surface, struct wl_output *output) {
    (void)surface;
    MlHost *h = (MlHost *)data;
    if (!h) return;
    h->output = output;
}

static void surface_leave(void *data, struct wl_surface *surface, struct wl_output *output) {
    (void)surface;
    MlHost *h = (MlHost *)data;
    if (!h) return;
    if (h->output == output) h->output = NULL;
}

static void surface_preferred_buffer_scale(void *data, struct wl_surface *surface,
                                           int32_t factor) {
    (void)surface;
    MlHost *h = (MlHost *)data;
    if (!h || factor <= 0) return;
    h->fb_scale = (uint32_t)factor;
    h->have_fb_scale = 1;
    if (!h->frac_active) set_scale_120(h, h->fb_scale * 120u);
}

static void surface_preferred_buffer_transform(void *data, struct wl_surface *surface,
                                               uint32_t transform) {
    (void)data; (void)surface; (void)transform;
}

static const struct wl_surface_listener k_surface_listener = {
    .enter = surface_enter,
    .leave = surface_leave,
    .preferred_buffer_scale = surface_preferred_buffer_scale,
    .preferred_buffer_transform = surface_preferred_buffer_transform,
};

static void wm_ping(void *data, struct xdg_wm_base *wm_base, uint32_t serial) {
    MlHost *h = (MlHost *)data;
    uint32_t ver = h->wl.proxy_get_version((struct wl_proxy *)wm_base);
    (void)h->wl.proxy_marshal_flags((struct wl_proxy *)wm_base, XDG_WM_BASE_PONG,
                                    NULL, ver, 0u, serial);
}

static const struct xdg_wm_base_listener k_wm_listener = {
    .ping = wm_ping,
};

static void toplevel_configure(void *data, struct xdg_toplevel *toplevel,
                               int32_t width, int32_t height, struct wl_array *states) {
    (void)toplevel;
    (void)states;
    MlHost *h = (MlHost *)data;
    if (!h || (width <= 0 && height <= 0)) return;
    uint32_t nw = width > 0 ? clamp_dim((uint32_t)width, h->w) : h->w;
    uint32_t nh = height > 0 ? clamp_dim((uint32_t)height, h->h) : h->h;
    if (nw == h->w && nh == h->h) return;
    h->w = nw;
    h->h = nh;
    if (h->ready) push_event(h, 1u, 0u, (int32_t)nw, (int32_t)nh);
}

static void toplevel_close(void *data, struct xdg_toplevel *toplevel) {
    (void)toplevel;
    MlHost *h = (MlHost *)data;
    if (h) push_event(h, 2u, 0u, 0, 0);
}

static void toplevel_configure_bounds(void *data, struct xdg_toplevel *toplevel,
                                      int32_t width, int32_t height) {
    (void)data; (void)toplevel; (void)width; (void)height;
}

static void toplevel_wm_capabilities(void *data, struct xdg_toplevel *toplevel,
                                     struct wl_array *capabilities) {
    (void)data; (void)toplevel; (void)capabilities;
}

static const struct xdg_toplevel_listener k_toplevel_listener = {
    .configure = toplevel_configure,
    .close = toplevel_close,
    .configure_bounds = toplevel_configure_bounds,
    .wm_capabilities = toplevel_wm_capabilities,
};

static void surface_configure(void *data, struct xdg_surface *xdg_surface, uint32_t serial) {
    MlHost *h = (MlHost *)data;
    uint32_t ver = h->wl.proxy_get_version((struct wl_proxy *)xdg_surface);
    (void)h->wl.proxy_marshal_flags((struct wl_proxy *)xdg_surface, XDG_SURFACE_ACK_CONFIGURE,
                                    NULL, ver, 0u, serial);
    h->configured = 1;
    if (h->surface) {
        uint32_t sver = h->wl.proxy_get_version((struct wl_proxy *)h->surface);
        (void)h->wl.proxy_marshal_flags((struct wl_proxy *)h->surface, WL_SURFACE_COMMIT,
                                        NULL, sver, 0u);
    }
}

static const struct xdg_surface_listener k_xdg_surface_listener = {
    .configure = surface_configure,
};

static void deco_configure(void *data, struct zxdg_toplevel_decoration_v1 *decoration,
                           uint32_t mode) {
    (void)data; (void)decoration; (void)mode;
}

static const struct zxdg_toplevel_decoration_v1_listener k_deco_listener = {
    .configure = deco_configure,
};

/* -------------------------------------------------------------------------- */
/* Data device (clipboard)                                                    */
/* -------------------------------------------------------------------------- */

struct wl_data_device_listener_full {
    void (*data_offer)(void *data, struct wl_data_device *dev, struct wl_data_offer *id);
    void (*enter)(void *data, struct wl_data_device *dev, uint32_t serial,
                  struct wl_surface *surface, int32_t x, int32_t y, struct wl_data_offer *id);
    void (*leave)(void *data, struct wl_data_device *dev);
    void (*motion)(void *data, struct wl_data_device *dev, uint32_t time_ms, int32_t x, int32_t y);
    void (*drop)(void *data, struct wl_data_device *dev);
    void (*selection)(void *data, struct wl_data_device *dev, struct wl_data_offer *id);
};

struct wl_data_offer_listener_t {
    void (*offer)(void *data, struct wl_data_offer *offer, const char *mime_type);
    void (*source_actions)(void *data, struct wl_data_offer *offer, uint32_t actions);
    void (*action)(void *data, struct wl_data_offer *offer, uint32_t action);
};

struct wl_data_source_listener_t {
    void (*target)(void *data, struct wl_data_source *source, const char *mime_type);
    void (*send)(void *data, struct wl_data_source *source, const char *mime_type, int32_t fd);
    void (*cancelled)(void *data, struct wl_data_source *source);
    void (*dnd_drop_performed)(void *data, struct wl_data_source *source);
    void (*dnd_finished)(void *data, struct wl_data_source *source);
    void (*action)(void *data, struct wl_data_source *source, uint32_t action);
};

static const struct wl_data_offer_listener_t k_offer_listener;
static const struct wl_data_source_listener_t k_source_listener;
static const struct wl_data_device_listener_full k_data_device_listener;

static void data_offer_offer(void *data, struct wl_data_offer *offer, const char *mime_type) {
    (void)data; (void)offer; (void)mime_type;
}

static void data_offer_source_actions(void *data, struct wl_data_offer *offer, uint32_t actions) {
    (void)data; (void)offer; (void)actions;
}

static void data_offer_action(void *data, struct wl_data_offer *offer, uint32_t action) {
    (void)data; (void)offer; (void)action;
}

static const struct wl_data_offer_listener_t k_offer_listener = {
    .offer = data_offer_offer,
    .source_actions = data_offer_source_actions,
    .action = data_offer_action,
};

static void source_target(void *data, struct wl_data_source *source, const char *mime_type) {
    (void)data; (void)source; (void)mime_type;
}

static void source_send(void *data, struct wl_data_source *source, const char *mime_type,
                        int32_t fd) {
    (void)source;
    MlHost *h = (MlHost *)data;
    if (fd < 0) return;
    (void)signal(SIGPIPE, SIG_IGN);
    int fl = fcntl(fd, F_GETFL, 0);
    if (fl >= 0) (void)fcntl(fd, F_SETFL, fl | O_NONBLOCK);
    const char *p = h && h->clip_data ? (const char *)h->clip_data : "";
    size_t left = h ? h->clip_len : 0u;
    int text_mime = mime_type && (strcmp(mime_type, "text/plain;charset=utf-8") == 0 ||
                                  strcmp(mime_type, "text/plain") == 0 ||
                                  strcmp(mime_type, "UTF8_STRING") == 0 ||
                                  strcmp(mime_type, "STRING") == 0);
    if (!text_mime) left = 0u;
    int waits = 0;
    while (left > 0u) {
        ssize_t n = write(fd, p, left);
        if (n > 0) {
            p += n;
            left -= (size_t)n;
            continue;
        }
        if (n < 0 && errno == EINTR) continue;
        if (n < 0 && (errno == EAGAIN || errno == EWOULDBLOCK)) {
            if (waits >= 4) break;
            waits++;
            struct pollfd pfd;
            pfd.fd = fd;
            pfd.events = POLLOUT;
            pfd.revents = 0;
            if (poll(&pfd, 1, 50) <= 0) break;
            if (pfd.revents & (POLLERR | POLLHUP | POLLNVAL)) break;
            continue;
        }
        break;
    }
    close(fd);
}

static void source_cancelled(void *data, struct wl_data_source *source) {
    (void)data; (void)source;
}

static void source_dnd_drop(void *data, struct wl_data_source *source) {
    (void)data; (void)source;
}

static void source_dnd_finished(void *data, struct wl_data_source *source) {
    (void)data; (void)source;
}

static void source_action(void *data, struct wl_data_source *source, uint32_t action) {
    (void)data; (void)source; (void)action;
}

static const struct wl_data_source_listener_t k_source_listener = {
    .target = source_target,
    .send = source_send,
    .cancelled = source_cancelled,
    .dnd_drop_performed = source_dnd_drop,
    .dnd_finished = source_dnd_finished,
    .action = source_action,
};

static void data_device_data_offer(void *data, struct wl_data_device *dev,
                                   struct wl_data_offer *id) {
    (void)data; (void)dev;
    MlHost *h = (MlHost *)data;
    if (!h || !id) return;
}

static void data_device_enter(void *data, struct wl_data_device *dev, uint32_t serial,
                              struct wl_surface *surface, int32_t x, int32_t y,
                              struct wl_data_offer *id) {
    (void)data; (void)dev; (void)serial; (void)surface; (void)x; (void)y; (void)id;
}

static void data_device_leave(void *data, struct wl_data_device *dev) {
    (void)data; (void)dev;
}

static void data_device_motion(void *data, struct wl_data_device *dev, uint32_t time_ms,
                               int32_t x, int32_t y) {
    (void)data; (void)dev; (void)time_ms; (void)x; (void)y;
}

static void data_device_drop(void *data, struct wl_data_device *dev) {
    (void)data; (void)dev;
}

static void data_device_selection(void *data, struct wl_data_device *dev,
                                  struct wl_data_offer *id) {
    (void)dev;
    MlHost *h = (MlHost *)data;
    if (!h) return;
    if (h->sel_offer && h->sel_offer != id)
        proxy_destroy_req(h, (struct wl_proxy *)h->sel_offer, DATA_OFFER_DESTROY);
    h->sel_offer = id;
    if (id) (void)h->wl.proxy_add_listener((struct wl_proxy *)id, &k_offer_listener, h);
}

static const struct wl_data_device_listener_full k_data_device_listener = {
    .data_offer = data_device_data_offer,
    .enter = data_device_enter,
    .leave = data_device_leave,
    .motion = data_device_motion,
    .drop = data_device_drop,
    .selection = data_device_selection,
};

static void data_device_ensure(MlHost *h) {
    if (!h || h->data_dev || !h->data_mgr || !h->seat || !h->if_data_device) return;
    uint32_t ver = h->wl.proxy_get_version((struct wl_proxy *)h->data_mgr);
    h->data_dev = (struct wl_data_device *)h->wl.proxy_marshal_flags(
        (struct wl_proxy *)h->data_mgr, DATA_MGR_GET_DEVICE, h->if_data_device,
        ver, 0u, NULL, h->seat);
    if (h->data_dev)
        (void)h->wl.proxy_add_listener((struct wl_proxy *)h->data_dev,
                                       &k_data_device_listener, h);
}

/* -------------------------------------------------------------------------- */
/* Pointer / keyboard                                                         */
/* -------------------------------------------------------------------------- */

/* Add 8 to the evdev code for xkbcommon lookups. */
static uint32_t current_mods(MlHost *h) {
    uint32_t m = 0u;
    if (!h || !h->xkb_state) return 0u;
    if (h->xkb.state_mod_name_is_active(h->xkb_state, "Shift", 8) > 0) m |= 1u;
    if (h->xkb.state_mod_name_is_active(h->xkb_state, "Control", 8) > 0) m |= 2u;
    if (h->xkb.state_mod_name_is_active(h->xkb_state, "Mod1", 8) > 0) m |= 4u;
    if (h->xkb.state_mod_name_is_active(h->xkb_state, "Super", 8) > 0) m |= 8u;
    else if (h->xkb.state_mod_name_is_active(h->xkb_state, "Mod4", 8) > 0) m |= 8u;
    return m;
}

static void cursor_device_ensure(MlHost *h) {
    if (!h || !h->ptr || !h->cursor_mgr || h->cursor_dev) return;
    uint32_t ver = h->wl.proxy_get_version((struct wl_proxy *)h->cursor_mgr);
    h->cursor_dev = (struct wp_cursor_shape_device_v1 *)h->wl.proxy_marshal_flags(
        (struct wl_proxy *)h->cursor_mgr, CURSOR_MGR_GET_POINTER,
        &wp_cursor_shape_device_v1_interface, ver, 0u, NULL, h->ptr);
}

static void cursor_apply(MlHost *h) {
    if (!h) return;
    cursor_device_ensure(h);
    if (!h->cursor_dev || !h->ptr_enter_serial) return;
    uint32_t shape = 1u;
    if (h->cursor_shape == 1u) shape = 4u;       /* pointer */
    else if (h->cursor_shape == 2u) shape = 9u;  /* text */
    uint32_t ver = h->wl.proxy_get_version((struct wl_proxy *)h->cursor_dev);
    (void)h->wl.proxy_marshal_flags((struct wl_proxy *)h->cursor_dev,
                                    CURSOR_DEV_SET_SHAPE, NULL, ver, 0u,
                                    h->ptr_enter_serial, shape);
}

static void ptr_enter(void *data, struct wl_pointer *pointer, uint32_t serial,
                      struct wl_surface *surface, int32_t sx, int32_t sy) {
    (void)pointer; (void)surface;
    MlHost *h = (MlHost *)data;
    if (!h) return;
    h->ptr_x = (int32_t)(sx / 256);
    h->ptr_y = (int32_t)(sy / 256);
    h->ptr_valid = 1;
    h->ptr_enter_serial = serial;
    h->input_serial = serial;
    cursor_apply(h);
    push_event(h, 5u, current_mods(h), h->ptr_x, h->ptr_y);
}

static void ptr_leave(void *data, struct wl_pointer *pointer, uint32_t serial,
                      struct wl_surface *surface) {
    (void)pointer; (void)serial; (void)surface;
    MlHost *h = (MlHost *)data;
    if (!h) return;
    h->ptr_valid = 0;
    h->ptr_enter_serial = 0;
    push_event(h, 9u, current_mods(h), 0, 0);
}

static void ptr_motion(void *data, struct wl_pointer *pointer, uint32_t time_ms,
                       int32_t sx, int32_t sy) {
    (void)pointer; (void)time_ms;
    MlHost *h = (MlHost *)data;
    if (!h) return;
    h->ptr_x = (int32_t)(sx / 256);
    h->ptr_y = (int32_t)(sy / 256);
    h->ptr_valid = 1;
    push_event(h, 5u, current_mods(h), h->ptr_x, h->ptr_y);
}

static void ptr_button(void *data, struct wl_pointer *pointer, uint32_t serial,
                       uint32_t time_ms, uint32_t button, uint32_t state) {
    (void)pointer; (void)time_ms;
    MlHost *h = (MlHost *)data;
    if (!h) return;
    h->input_serial = serial;
    uint32_t btn = 0u;
    if (button == BTN_LEFT) btn = 1u;
    else if (button == BTN_MIDDLE) btn = 2u;
    else if (button == BTN_RIGHT) btn = 3u;
    if (btn == 0u) return;
    uint32_t mods = current_mods(h) | (btn << 8);
    uint32_t kind = state == 1u ? 3u : 4u;
    push_event(h, kind, mods, h->ptr_x, h->ptr_y);
}

/* 120 high-res units = 48 logical px; legacy axis units use the same scale. */
static double axis_delta_px_locked(MlHost *h, uint32_t axis, double delta) {
    if (axis > 1u) return 0.0;
    double *acc = axis == WL_POINTER_AXIS_VERTICAL_SCROLL ? &h->axis_acc_y : &h->axis_acc_x;
    *acc += delta;
    double out = 0.0;
    if (*acc >= 1.0) {
        out = floor(*acc);
        *acc -= out;
    } else if (*acc <= -1.0) {
        out = ceil(*acc);
        *acc -= out;
    }
    return out;
}

static void ptr_axis(void *data, struct wl_pointer *pointer, uint32_t time_ms,
                     uint32_t axis, int32_t value) {
    (void)pointer; (void)time_ms;
    MlHost *h = (MlHost *)data;
    if (!h || axis > 1u) return;
    if (h->axis_v120_seen[axis]) return;
    double delta = ((double)value / 256.0) * 4.8;
    if (axis == WL_POINTER_AXIS_VERTICAL_SCROLL) h->axis_pending_y += delta;
    else h->axis_pending_x += delta;
}

static void ptr_frame(void *data, struct wl_pointer *pointer) {
    (void)pointer;
    MlHost *h = (MlHost *)data;
    if (!h) return;
    h->axis_v120_seen[0] = 0;
    h->axis_v120_seen[1] = 0;
    double dx = 0.0, dy = 0.0;
    if (h->axis_pending_x != 0.0) {
        dx = axis_delta_px_locked(h, WL_POINTER_AXIS_HORIZONTAL_SCROLL,
                                  h->axis_pending_x);
        h->axis_pending_x = 0.0;
    }
    if (h->axis_pending_y != 0.0) {
        dy = axis_delta_px_locked(h, WL_POINTER_AXIS_VERTICAL_SCROLL,
                                  h->axis_pending_y);
        h->axis_pending_y = 0.0;
    }
    if (dx != 0.0 || dy != 0.0) {
        int32_t ix = (int32_t)dx;
        int32_t iy = (int32_t)dy;
        if (ix != 0 || iy != 0) push_event(h, 6u, current_mods(h), ix, iy);
    }
}

static void ptr_axis_source(void *data, struct wl_pointer *pointer, uint32_t source) {
    (void)data; (void)pointer; (void)source;
}

static void ptr_axis_stop(void *data, struct wl_pointer *pointer, uint32_t time_ms, uint32_t axis) {
    (void)pointer; (void)time_ms;
    MlHost *h = (MlHost *)data;
    if (!h || axis > 1u) return;
    if (axis == WL_POINTER_AXIS_VERTICAL_SCROLL) {
        h->axis_acc_y = 0.0;
        if (h->axis_pending_y != 0.0) {
            double dy = axis_delta_px_locked(h, axis, h->axis_pending_y);
            h->axis_pending_y = 0.0;
            if ((int32_t)dy != 0) push_event(h, 6u, current_mods(h), 0, (int32_t)dy);
        }
    } else if (axis == WL_POINTER_AXIS_HORIZONTAL_SCROLL) {
        h->axis_acc_x = 0.0;
        if (h->axis_pending_x != 0.0) {
            double dx = axis_delta_px_locked(h, axis, h->axis_pending_x);
            h->axis_pending_x = 0.0;
            if ((int32_t)dx != 0) push_event(h, 6u, current_mods(h), (int32_t)dx, 0);
        }
    }
}

static void ptr_axis_discrete(void *data, struct wl_pointer *pointer, uint32_t axis, int32_t discrete) {
    (void)data; (void)pointer; (void)axis; (void)discrete;
}

static void ptr_axis_value120(void *data, struct wl_pointer *pointer, uint32_t axis, int32_t value120) {
    (void)pointer;
    MlHost *h = (MlHost *)data;
    if (!h || axis > 1u) return;
    h->axis_v120_seen[axis] = 1;
    double delta = (double)value120 * 48.0 / 120.0;
    if (axis == WL_POINTER_AXIS_VERTICAL_SCROLL) h->axis_pending_y += delta;
    else h->axis_pending_x += delta;
}

static void ptr_axis_relative(void *data, struct wl_pointer *pointer, uint32_t axis, uint32_t direction) {
    (void)data; (void)pointer; (void)axis; (void)direction;
}

static const struct wl_pointer_listener k_pointer_listener = {
    .enter = ptr_enter,
    .leave = ptr_leave,
    .motion = ptr_motion,
    .button = ptr_button,
    .axis = ptr_axis,
    .frame = ptr_frame,
    .axis_source = ptr_axis_source,
    .axis_stop = ptr_axis_stop,
    .axis_discrete = ptr_axis_discrete,
    .axis_value120 = ptr_axis_value120,
    .axis_relative_direction = ptr_axis_relative,
};

static void repeat_cancel(MlHost *h) {
    if (!h) return;
    h->repeat_active = 0;
    h->repeat_key = 0;
}

static void keymap_replace(MlHost *h, const char *text) {
    if (!h || !h->xkb_ctx || !text) return;
    struct xkb_keymap *map = h->xkb.keymap_new_from_string(h->xkb_ctx, text, 1, 0);
    if (!map) return;
    struct xkb_state *st = h->xkb.state_new(map);
    if (!st) {
        h->xkb.keymap_unref(map);
        return;
    }
    if (h->xkb_state) h->xkb.state_unref(h->xkb_state);
    if (h->xkb_map) h->xkb.keymap_unref(h->xkb_map);
    h->xkb_map = map;
    h->xkb_state = st;
}

static void kbd_keymap(void *data, struct wl_keyboard *keyboard, uint32_t format,
                       int32_t fd, uint32_t size) {
    (void)keyboard;
    MlHost *h = (MlHost *)data;
    if (!h || !h->xkb_ctx || format != 1u || size == 0u) {
        if (fd >= 0) close(fd);
        return;
    }
    void *map = mmap(NULL, (size_t)size, PROT_READ, MAP_PRIVATE, fd, 0);
    close(fd);
    if (map == MAP_FAILED) return;
    char *text = (char *)malloc((size_t)size + 1u);
    if (text) {
        memcpy(text, map, (size_t)size);
        text[size] = '\0';
        keymap_replace(h, text);
        free(text);
    }
    munmap(map, (size_t)size);
}

static void kbd_enter(void *data, struct wl_keyboard *keyboard, uint32_t serial,
                      struct wl_surface *surface, struct wl_array *keys) {
    (void)keyboard; (void)surface; (void)keys;
    MlHost *h = (MlHost *)data;
    if (!h) return;
    h->has_focus = 1;
    h->input_serial = serial;
}

static void kbd_leave(void *data, struct wl_keyboard *keyboard, uint32_t serial,
                      struct wl_surface *surface) {
    (void)keyboard; (void)serial; (void)surface;
    MlHost *h = (MlHost *)data;
    if (!h) return;
    h->has_focus = 0;
    repeat_cancel(h);
    if (h->xkb.compose_state_reset && h->compose_state) h->xkb.compose_state_reset(h->compose_state);
    if (h->xkb_state)
        (void)h->xkb.state_update_mask(h->xkb_state, 0, 0, 0, 0, 0, 0);
}

static int32_t named_key_code(uint32_t sym) {
    switch (sym) {
        case 0xff08u: return 1;  /* BackSpace */
        case 0xffffu: return 2;  /* Delete */
        case 0xff0du: case 0xff8du: return 3; /* Return / KP_Enter */
        case 0xff1bu: return 4;  /* Escape */
        case 0xff09u: case 0xfe20u: return 5; /* Tab / ISO_Left_Tab */
        case 0xff51u: return 6;  /* Left */
        case 0xff53u: return 7;  /* Right */
        case 0xff52u: return 8;  /* Up */
        case 0xff54u: return 9;  /* Down */
        case 0xff50u: return 10; /* Home */
        case 0xff57u: return 11; /* End */
        case 0xff55u: return 12; /* Page_Up */
        case 0xff56u: return 13; /* Page_Down */
        case 0xffbfu: return 14; /* F2 */
        case 0xff96u: return 6;  /* KP_Left */
        case 0xff98u: return 7;  /* KP_Right */
        case 0xff97u: return 8;  /* KP_Up */
        case 0xff99u: return 9;  /* KP_Down */
        case 0xff95u: return 10; /* KP_Home */
        case 0xff9cu: return 11; /* KP_End */
        case 0xff9au: return 12; /* KP_Page_Up */
        case 0xff9bu: return 13; /* KP_Page_Down */
        case 0xff9fu: return 2;  /* KP_Delete */
        default: return 0;
    }
}

static int32_t evdev_named_key_code(uint32_t key) {
    switch (key) {
        case KEY_BACKSPACE: return 1;
        case KEY_DELETE: return 2;
        case KEY_ENTER: case KEY_KPENTER: return 3;
        case KEY_ESC: return 4;
        case KEY_TAB: return 5;
        case KEY_LEFT: return 6;
        case KEY_RIGHT: return 7;
        case KEY_UP: return 8;
        case KEY_DOWN: return 9;
        case KEY_HOME: return 10;
        case KEY_END: return 11;
        case KEY_PAGEUP: return 12;
        case KEY_PAGEDOWN: return 13;
        case KEY_F2: return 14;
        default: return 0;
    }
}

static void repeat_start(MlHost *h, uint32_t key, uint32_t kind, uint32_t mods, int32_t a) {
    if (!h || h->repeat_rate <= 0) return;
    uint64_t delay = (uint64_t)(h->repeat_delay_ms > 0 ? h->repeat_delay_ms : 400);
    uint64_t rate = (uint64_t)h->repeat_rate;
    if (rate > 1000u) rate = 1000u;
    h->repeat_active = 1;
    h->repeat_key = key;
    h->repeat_kind = kind;
    h->repeat_mods = mods;
    h->repeat_a = a;
    h->repeat_interval_ns = 1000000000ull / rate;
    h->repeat_next_ns = now_ns() + delay * 1000000ull;
}

static void repeat_tick(MlHost *h) {
    if (!h || !h->repeat_active || h->repeat_interval_ns == 0u) return;
    uint64_t now = now_ns();
    int guard = 0;
    while (h->repeat_active && now >= h->repeat_next_ns && guard < 8) {
        push_event(h, h->repeat_kind, h->repeat_mods, h->repeat_a, 0);
        h->repeat_next_ns += h->repeat_interval_ns;
        guard++;
    }
    if (h->repeat_active && now >= h->repeat_next_ns)
        h->repeat_next_ns = now + h->repeat_interval_ns;
}

static void kbd_key(void *data, struct wl_keyboard *keyboard, uint32_t serial,
                    uint32_t time_ms, uint32_t key, uint32_t state) {
    (void)keyboard; (void)time_ms;
    MlHost *h = (MlHost *)data;
    if (!h) return;
    h->input_serial = serial;
    if (state == 0u) {
        if (h->repeat_active && h->repeat_key == key) repeat_cancel(h);
        return;
    }
    if (state != 1u) return;

    if (!h->xkb_state) {
        int32_t named = evdev_named_key_code(key);
        if (named != 0) {
            push_event(h, 7u, 0u, named, 0);
            repeat_start(h, key, 7u, 0u, named);
        }
        return;
    }

    uint32_t kc = key + 8u;
    uint32_t sym = h->xkb.state_key_get_one_sym(h->xkb_state, kc);
    uint32_t mods = current_mods(h);

    int32_t named = named_key_code(sym);
    if (named == 0 && (sym == 0u || sym == 0xffffffu)) named = evdev_named_key_code(key);
    if (named != 0) {
        push_event(h, 7u, mods, named, 0);
        repeat_start(h, key, 7u, mods, named);
        return;
    }

    int shortcut_mode = (mods & (2u | 4u | 8u)) != 0u;

    /* Dead keys / compose table (pt-BR ~ ´ ^ ` etc). */
    if (!shortcut_mode && h->compose_state && h->xkb.compose_state_feed &&
        h->xkb.compose_state_get_status) {
        if (h->xkb.compose_state_feed(h->compose_state, sym) != 0) {
            int status = h->xkb.compose_state_get_status(h->compose_state);
            /* 1 = COMPOSING, 2 = COMPOSED, 3 = CANCELLED, 0 = NOTHING */
            if (status == 1) return;
            if (status == 2) {
                char buf[64];
                int n = 0;
                if (h->xkb.compose_state_get_utf8)
                    n = h->xkb.compose_state_get_utf8(h->compose_state, buf, sizeof(buf));
                if (h->xkb.compose_state_reset)
                    h->xkb.compose_state_reset(h->compose_state);
                if (n > 0) {
                    uint64_t pos = 0;
                    uint32_t cp = utf8_next_decoded((const uint8_t *)buf, (uint64_t)n, &pos);
                    if (cp >= 32u && cp != 127u) push_event(h, 8u, mods, (int32_t)cp, 0);
                }
                return;
            }
            if (status == 3) {
                if (h->xkb.compose_state_reset)
                    h->xkb.compose_state_reset(h->compose_state);
                return;
            }
        }
    }

    if (shortcut_mode) {
        uint32_t ch = h->xkb.keysym_to_utf32(sym);
        if (ch >= 'A' && ch <= 'Z') ch += 32u;
        if (ch >= 32u && ch <= 126u) {
            push_event(h, 7u, mods, (int32_t)ch, 0);
            repeat_start(h, key, 7u, mods, (int32_t)ch);
        }
        return;
    }

    uint32_t ch = h->xkb.state_key_get_utf32(h->xkb_state, kc);
    if (ch >= 32u && ch != 127u && ch <= 0x10FFFFu &&
        !(ch >= 0xD800u && ch <= 0xDFFFu) && !(ch >= 0xF700u && ch <= 0xF8FFu)) {
        push_event(h, 8u, mods, (int32_t)ch, 0);
        repeat_start(h, key, 8u, mods, (int32_t)ch);
    }
}

static void kbd_modifiers(void *data, struct wl_keyboard *keyboard, uint32_t serial,
                          uint32_t depressed, uint32_t latched, uint32_t locked, uint32_t group) {
    (void)keyboard; (void)serial;
    MlHost *h = (MlHost *)data;
    if (h && h->xkb_state)
        (void)h->xkb.state_update_mask(h->xkb_state, depressed, latched, locked, 0, 0, group);
}

static void kbd_repeat_info(void *data, struct wl_keyboard *keyboard, int32_t rate, int32_t delay) {
    (void)keyboard;
    MlHost *h = (MlHost *)data;
    if (!h) return;
    h->repeat_rate = rate;
    h->repeat_delay_ms = delay;
    if (rate <= 0) repeat_cancel(h);
}

static const struct wl_keyboard_listener k_keyboard_listener = {
    .keymap = kbd_keymap,
    .enter = kbd_enter,
    .leave = kbd_leave,
    .key = kbd_key,
    .modifiers = kbd_modifiers,
    .repeat_info = kbd_repeat_info,
};

static void seat_caps(void *data, struct wl_seat *seat, uint32_t caps) {
    MlHost *h = (MlHost *)data;
    if (!h) return;
    if ((caps & WL_SEAT_CAPABILITY_POINTER) && !h->ptr) {
        h->ptr = (struct wl_pointer *)new_proxy(h, (struct wl_proxy *)seat,
                                                WL_SEAT_GET_POINTER, h->if_pointer);
        if (h->ptr)
            (void)h->wl.proxy_add_listener((struct wl_proxy *)h->ptr, &k_pointer_listener, h);
        cursor_device_ensure(h);
    } else if (!(caps & WL_SEAT_CAPABILITY_POINTER) && h->ptr) {
        if (h->cursor_dev) {
            proxy_destroy_req(h, (struct wl_proxy *)h->cursor_dev, CURSOR_DEV_DESTROY);
            h->cursor_dev = NULL;
        }
        if (h->wl.proxy_get_version((struct wl_proxy *)h->ptr) >= 3u)
            proxy_destroy_req(h, (struct wl_proxy *)h->ptr, WL_POINTER_RELEASE);
        else
            h->wl.proxy_destroy((struct wl_proxy *)h->ptr);
        h->ptr = NULL;
    }
    if ((caps & WL_SEAT_CAPABILITY_KEYBOARD) && !h->kbd) {
        h->kbd = (struct wl_keyboard *)new_proxy(h, (struct wl_proxy *)seat,
                                                 WL_SEAT_GET_KEYBOARD, h->if_keyboard);
        if (h->kbd)
            (void)h->wl.proxy_add_listener((struct wl_proxy *)h->kbd, &k_keyboard_listener, h);
    } else if (!(caps & WL_SEAT_CAPABILITY_KEYBOARD) && h->kbd) {
        if (h->wl.proxy_get_version((struct wl_proxy *)h->kbd) >= 3u)
            proxy_destroy_req(h, (struct wl_proxy *)h->kbd, WL_KEYBOARD_RELEASE);
        else
            h->wl.proxy_destroy((struct wl_proxy *)h->kbd);
        h->kbd = NULL;
    }
    data_device_ensure(h);
}

static void seat_name(void *data, struct wl_seat *seat, const char *name) {
    (void)data; (void)seat; (void)name;
}

static const struct wl_seat_listener k_seat_listener = {
    .capabilities = seat_caps,
    .name = seat_name,
};

static void *bind_global(MlHost *h, uint32_t name, const char *ifname,
                         const struct wl_interface *iface, uint32_t max_ver,
                         uint32_t advertised) {
    uint32_t ver = min_u32(advertised, max_ver);
    if (ver < 1u) ver = 1u;
    return h->wl.proxy_marshal_flags((struct wl_proxy *)h->registry, WL_REGISTRY_BIND,
                                     iface, ver, 0u, name, ifname, ver, NULL);
}

static void reg_global(void *data, struct wl_registry *registry, uint32_t name,
                       const char *interface, uint32_t version) {
    MlHost *h = (MlHost *)data;
    (void)registry;
    if (!h || !interface) return;
    if (strcmp(interface, "wl_compositor") == 0 && !h->comp) {
        h->comp = (struct wl_compositor *)bind_global(h, name, "wl_compositor",
                                                      h->if_compositor, 6u, version);
    } else if (strcmp(interface, "wl_shm") == 0 && !h->shm) {
        h->shm = (struct wl_shm *)bind_global(h, name, "wl_shm", h->if_shm, 1u, version);
        if (h->shm)
            (void)h->wl.proxy_add_listener((struct wl_proxy *)h->shm, &k_shm_listener, h);
    } else if (strcmp(interface, "xdg_wm_base") == 0 && !h->wm_base) {
        h->wm_base = (struct xdg_wm_base *)bind_global(h, name, "xdg_wm_base",
                                                       &xdg_wm_base_interface, 4u, version);
        if (h->wm_base)
            (void)h->wl.proxy_add_listener((struct wl_proxy *)h->wm_base, &k_wm_listener, h);
    } else if (strcmp(interface, "wl_seat") == 0 && !h->seat) {
        h->seat = (struct wl_seat *)bind_global(h, name, "wl_seat", h->if_seat, 5u, version);
        if (h->seat)
            (void)h->wl.proxy_add_listener((struct wl_proxy *)h->seat, &k_seat_listener, h);
    } else if (strcmp(interface, "zxdg_decoration_manager_v1") == 0 && !h->deco_mgr) {
        h->deco_mgr = (struct zxdg_decoration_manager_v1 *)bind_global(
            h, name, "zxdg_decoration_manager_v1", &zxdg_decoration_manager_v1_interface, 1u, version);
    } else if (strcmp(interface, "wl_output") == 0 && !h->output && h->if_output) {
        h->output = (struct wl_output *)bind_global(h, name, "wl_output",
                                                    h->if_output, 2u, version);
        if (h->output)
            (void)h->wl.proxy_add_listener((struct wl_proxy *)h->output, &k_output_listener, h);
    } else if (strcmp(interface, "wp_fractional_scale_manager_v1") == 0 && !h->frac_mgr) {
        h->frac_mgr = (struct wp_fractional_scale_manager_v1 *)bind_global(
            h, name, "wp_fractional_scale_manager_v1",
            &wp_fractional_scale_manager_v1_interface, 1u, version);
    } else if (strcmp(interface, "wp_viewporter") == 0 && !h->viewporter) {
        h->viewporter = (struct wp_viewporter *)bind_global(
            h, name, "wp_viewporter", &wp_viewporter_interface, 1u, version);
    } else if (strcmp(interface, "wp_cursor_shape_manager_v1") == 0 && !h->cursor_mgr) {
        h->cursor_mgr = (struct wp_cursor_shape_manager_v1 *)bind_global(
            h, name, "wp_cursor_shape_manager_v1",
            &wp_cursor_shape_manager_v1_interface, 2u, version);
    } else if (strcmp(interface, "wl_data_device_manager") == 0 && !h->data_mgr &&
               h->if_data_device_manager) {
        h->data_mgr = (struct wl_data_device_manager *)bind_global(
            h, name, "wl_data_device_manager", h->if_data_device_manager, 3u, version);
    }
}

static void reg_global_remove(void *data, struct wl_registry *registry, uint32_t name) {
    (void)data; (void)registry; (void)name;
}

static const struct wl_registry_listener k_registry_listener = {
    .global = reg_global,
    .global_remove = reg_global_remove,
};

/* -------------------------------------------------------------------------- */
/* Runtime library loading                                                    */
/* -------------------------------------------------------------------------- */

static int load_wayland(MlHost *h) {
    h->wl_lib = dlopen("libwayland-client.so.0", RTLD_LAZY | RTLD_LOCAL);
    if (!h->wl_lib) return 0;

#define LOAD_WL_FN(field, sym) \
    do { if (!load_fn(h->wl_lib, (sym), &h->wl.field, sizeof(h->wl.field))) return 0; } while (0)
#define LOAD_WL_IF(field, sym) \
    do { if (!load_fn(h->wl_lib, (sym), &h->field, sizeof(h->field))) return 0; } while (0)
#define LOAD_WL_IF_OPT(field, sym) \
    (void)load_fn(h->wl_lib, (sym), &h->field, sizeof(h->field))

    LOAD_WL_FN(display_connect, "wl_display_connect");
    LOAD_WL_FN(display_disconnect, "wl_display_disconnect");
    LOAD_WL_FN(display_get_fd, "wl_display_get_fd");
    LOAD_WL_FN(display_flush, "wl_display_flush");
    LOAD_WL_FN(display_dispatch_pending, "wl_display_dispatch_pending");
    LOAD_WL_FN(display_prepare_read, "wl_display_prepare_read");
    LOAD_WL_FN(display_read_events, "wl_display_read_events");
    LOAD_WL_FN(display_cancel_read, "wl_display_cancel_read");
    LOAD_WL_FN(display_roundtrip, "wl_display_roundtrip");
    LOAD_WL_FN(display_get_error, "wl_display_get_error");
    LOAD_WL_FN(proxy_marshal_flags, "wl_proxy_marshal_flags");
    LOAD_WL_FN(proxy_add_listener, "wl_proxy_add_listener");
    LOAD_WL_FN(proxy_get_version, "wl_proxy_get_version");
    LOAD_WL_FN(proxy_destroy, "wl_proxy_destroy");

    LOAD_WL_IF(if_compositor, "wl_compositor_interface");
    LOAD_WL_IF(if_surface, "wl_surface_interface");
    LOAD_WL_IF(if_registry, "wl_registry_interface");
    LOAD_WL_IF(if_shm, "wl_shm_interface");
    LOAD_WL_IF(if_shm_pool, "wl_shm_pool_interface");
    LOAD_WL_IF(if_buffer, "wl_buffer_interface");
    LOAD_WL_IF(if_seat, "wl_seat_interface");
    LOAD_WL_IF(if_pointer, "wl_pointer_interface");
    LOAD_WL_IF(if_keyboard, "wl_keyboard_interface");
    LOAD_WL_IF_OPT(if_output, "wl_output_interface");
    LOAD_WL_IF_OPT(if_data_device_manager, "wl_data_device_manager_interface");
    LOAD_WL_IF_OPT(if_data_device, "wl_data_device_interface");
    LOAD_WL_IF_OPT(if_data_offer, "wl_data_offer_interface");
    LOAD_WL_IF_OPT(if_data_source, "wl_data_source_interface");

#undef LOAD_WL_FN
#undef LOAD_WL_IF
#undef LOAD_WL_IF_OPT
    return 1;
}

static int load_xkb(MlHost *h) {
    h->xkb_lib = dlopen("libxkbcommon.so.0", RTLD_LAZY | RTLD_LOCAL);
    if (!h->xkb_lib) return 0;
#define LOAD_XKB(field, sym) \
    do { if (!load_fn(h->xkb_lib, (sym), &h->xkb.field, sizeof(h->xkb.field))) return 0; } while (0)
    LOAD_XKB(context_new, "xkb_context_new");
    LOAD_XKB(context_unref, "xkb_context_unref");
    LOAD_XKB(keymap_new_from_string, "xkb_keymap_new_from_string");
    LOAD_XKB(keymap_unref, "xkb_keymap_unref");
    LOAD_XKB(state_new, "xkb_state_new");
    LOAD_XKB(state_unref, "xkb_state_unref");
    LOAD_XKB(state_update_mask, "xkb_state_update_mask");
    LOAD_XKB(state_key_get_one_sym, "xkb_state_key_get_one_sym");
    LOAD_XKB(state_key_get_utf32, "xkb_state_key_get_utf32");
    LOAD_XKB(state_mod_name_is_active, "xkb_state_mod_name_is_active");
    LOAD_XKB(keysym_to_utf32, "xkb_keysym_to_utf32");
#undef LOAD_XKB
/* Optional compose symbols for dead keys; absence degrades gracefully. */
    (void)load_fn(h->xkb_lib, "xkb_compose_table_new_from_locale",
                  &h->xkb.compose_table_new_from_locale, sizeof(h->xkb.compose_table_new_from_locale));
    (void)load_fn(h->xkb_lib, "xkb_compose_table_unref",
                  &h->xkb.compose_table_unref, sizeof(h->xkb.compose_table_unref));
    (void)load_fn(h->xkb_lib, "xkb_compose_state_new",
                  &h->xkb.compose_state_new, sizeof(h->xkb.compose_state_new));
    (void)load_fn(h->xkb_lib, "xkb_compose_state_unref",
                  &h->xkb.compose_state_unref, sizeof(h->xkb.compose_state_unref));
    (void)load_fn(h->xkb_lib, "xkb_compose_state_feed",
                  &h->xkb.compose_state_feed, sizeof(h->xkb.compose_state_feed));
    (void)load_fn(h->xkb_lib, "xkb_compose_state_reset",
                  &h->xkb.compose_state_reset, sizeof(h->xkb.compose_state_reset));
    (void)load_fn(h->xkb_lib, "xkb_compose_state_get_status",
                  &h->xkb.compose_state_get_status, sizeof(h->xkb.compose_state_get_status));
    (void)load_fn(h->xkb_lib, "xkb_compose_state_get_utf8",
                  &h->xkb.compose_state_get_utf8, sizeof(h->xkb.compose_state_get_utf8));
    h->xkb_ctx = h->xkb.context_new(0);
    if (!h->xkb_ctx) return 0;
    if (h->xkb.compose_table_new_from_locale && h->xkb.compose_state_new) {
        const char *loc = getenv("LC_ALL");
        if (!loc || !loc[0]) loc = getenv("LC_CTYPE");
        if (!loc || !loc[0]) loc = getenv("LANG");
        if (!loc || !loc[0]) loc = "C";
        h->compose_table = ((void *(*)(void *, const char *, int))
                            h->xkb.compose_table_new_from_locale)(h->xkb_ctx, loc, 0);
        if (!h->compose_table) {
            /* Retry with a bare language tag (e.g. "pt_BR"). */
            char tag[32];
            size_t n = 0;
            while (loc[n] && loc[n] != '.' && loc[n] != '@' && n + 1u < sizeof(tag)) {
                tag[n] = loc[n];
                n++;
            }
            tag[n] = '\0';
            if (n > 0u)
                h->compose_table = ((void *(*)(void *, const char *, int))
                                    h->xkb.compose_table_new_from_locale)(h->xkb_ctx, tag, 0);
        }
        if (h->compose_table)
            h->compose_state = h->xkb.compose_state_new(h->compose_table, 0);
    }
    return 1;
}

/* -------------------------------------------------------------------------- */
/* Font discovery / loading                                                   */
/* -------------------------------------------------------------------------- */

static const char *const k_font_paths[ML_FACE_COUNT][8] = {
    { /* 0: Regular */
        "/usr/share/fonts/noto/NotoSans-Regular.ttf",
        "/usr/share/fonts/TTF/LiberationSans-Regular.ttf",
        "/usr/share/fonts/liberation/LiberationSans-Regular.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
        "/usr/share/fonts/TTF/DejaVuSans.ttf",
        NULL
    },
    { /* 1: Bold */
        "/usr/share/fonts/noto/NotoSans-Bold.ttf",
        "/usr/share/fonts/TTF/LiberationSans-Bold.ttf",
        "/usr/share/fonts/liberation/LiberationSans-Bold.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf",
        "/usr/share/fonts/TTF/DejaVuSans-Bold.ttf",
        NULL
    },
    { /* 2: Mono */
        "/usr/share/fonts/TTF/JetBrainsMonoNerdFont-Regular.ttf",
        "/usr/share/fonts/TTF/JetBrainsMono-Regular.ttf",
        "/usr/share/fonts/noto/NotoSansMono-Regular.ttf",
        "/usr/share/fonts/TTF/DejaVuSansMono.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf",
        NULL
    },
    { /* 3: Italic */
        "/usr/share/fonts/noto/NotoSans-Italic.ttf",
        "/usr/share/fonts/TTF/LiberationSans-Italic.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans-Oblique.ttf",
        "/usr/share/fonts/TTF/DejaVuSans-Oblique.ttf",
        NULL
    }
};

static const char *const k_sym_paths[ML_SYM_FACES] = {
    "/usr/share/fonts/noto/NotoSansSymbols2-Regular.ttf",
    "/usr/share/fonts/noto/NotoSansSymbols-Regular.ttf",
    "/usr/share/fonts/TTF/JetBrainsMonoNerdFont-Regular.ttf",
    "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf"
};

typedef struct FcPattern FcPattern;
typedef struct FcConfig FcConfig;

static int fc_find_path(const char *desc, char *out, size_t cap) {
    void *lib = dlopen("libfontconfig.so.1", RTLD_LAZY | RTLD_LOCAL);
    if (!lib) return 0;
    FcConfig *(*init_load)(void) = NULL;
    FcPattern *(*name_parse)(const unsigned char *) = NULL;
    int (*config_substitute)(FcConfig *, FcPattern *, int) = NULL;
    void (*default_substitute)(FcPattern *) = NULL;
    FcPattern *(*font_match)(FcConfig *, FcPattern *, int *) = NULL;
    int (*pattern_get_string)(const FcPattern *, const char *, int, unsigned char **) = NULL;
    void (*pattern_destroy)(FcPattern *) = NULL;
    void (*config_destroy)(FcConfig *) = NULL;
    void (*fc_fini)(void) = NULL;

    int ok = load_fn(lib, "FcInitLoadConfigAndFonts", &init_load, sizeof(init_load)) &&
             load_fn(lib, "FcNameParse", &name_parse, sizeof(name_parse)) &&
             load_fn(lib, "FcConfigSubstitute", &config_substitute, sizeof(config_substitute)) &&
             load_fn(lib, "FcDefaultSubstitute", &default_substitute, sizeof(default_substitute)) &&
             load_fn(lib, "FcFontMatch", &font_match, sizeof(font_match)) &&
             load_fn(lib, "FcPatternGetString", &pattern_get_string, sizeof(pattern_get_string)) &&
             load_fn(lib, "FcPatternDestroy", &pattern_destroy, sizeof(pattern_destroy)) &&
             load_fn(lib, "FcConfigDestroy", &config_destroy, sizeof(config_destroy)) &&
             load_fn(lib, "FcFini", &fc_fini, sizeof(fc_fini));
    if (!ok) {
        dlclose(lib);
        return 0;
    }

    int found = 0;
    FcConfig *cfg = init_load();
    FcPattern *pat = name_parse((const unsigned char *)desc);
    if (cfg && pat) {
        (void)config_substitute(cfg, pat, 0);
        default_substitute(pat);
        int result = 0;
        FcPattern *match = font_match(cfg, pat, &result);
        if (match) {
            unsigned char *file = NULL;
            if (pattern_get_string(match, "file", 0, &file) == 0 && file) {
                size_t n = strlen((const char *)file);
                if (n > 0u && n < cap) {
                    memcpy(out, file, n + 1u);
                    found = 1;
                }
            }
            pattern_destroy(match);
        }
    }
    if (pat) pattern_destroy(pat);
    if (cfg) config_destroy(cfg);
    fc_fini();
    dlclose(lib);
    return found;
}

static int find_face_path(uint32_t face, char *out, size_t cap) {
    if (face >= ML_FACE_COUNT) return 0;
    for (size_t i = 0; i < 8 && k_font_paths[face][i]; i++) {
        const char *p = k_font_paths[face][i];
        if (access(p, R_OK) == 0) {
            size_t n = strlen(p);
            if (n < cap) {
                memcpy(out, p, n + 1u);
                return 1;
            }
        }
    }
    static const char *const queries[ML_FACE_COUNT] = {
        "sans-serif",
        "sans-serif:weight=bold",
        "monospace",
        "sans-serif:slant=italic"
    };
    return fc_find_path(queries[face], out, cap);
}

static int face_path_already_loaded(MlHost *h, const char *path, uint32_t upto) {
    for (uint32_t i = 0; i < upto && i < ML_TOTAL_FACES; i++) {
        if (h->face_path[i][0] && strcmp(h->face_path[i], path) == 0) return 1;
    }
    return 0;
}

static int ensure_fonts(MlHost *h) {
    if (!h) return 0;
    if (h->fonts_tried) return h->faces[0] != NULL;
    h->fonts_tried = 1;

    h->arena = (uint8_t *)malloc(ML_GLYPH_ARENA);
    if (!h->arena) return 0;

    h->ft_lib = dlopen("libfreetype.so.6", RTLD_LAZY | RTLD_LOCAL);
    if (!h->ft_lib) return 0;

#define LOAD_FT(field, sym) \
    do { if (!load_fn(h->ft_lib, (sym), &h->ft.field, sizeof(h->ft.field))) return 0; } while (0)
    LOAD_FT(init_freetype, "FT_Init_FreeType");
    LOAD_FT(done_freetype, "FT_Done_FreeType");
    LOAD_FT(new_face, "FT_New_Face");
    LOAD_FT(set_char_size, "FT_Set_Char_Size");
    LOAD_FT(get_char_index, "FT_Get_Char_Index");
    LOAD_FT(load_glyph, "FT_Load_Glyph");
#undef LOAD_FT
    (void)load_fn(h->ft_lib, "FT_Done_Face", &h->ft.done_face, sizeof(h->ft.done_face));
    (void)load_fn(h->ft_lib, "FT_Get_Kerning", &h->ft.get_kerning, sizeof(h->ft.get_kerning));

    if (h->ft.init_freetype(&h->ft_library) != 0) {
        h->ft_library = NULL;
        return 0;
    }

    for (uint32_t f = 0; f < ML_FACE_COUNT; f++) {
        char path[512];
        if (!find_face_path(f, path, sizeof(path))) continue;
        void *face = NULL;
        if (h->ft.new_face(h->ft_library, path, 0, &face) == 0 && face) {
            h->faces[f] = face;
            size_t n = strlen(path);
            if (n >= sizeof(h->face_path[f])) n = sizeof(h->face_path[f]) - 1u;
            memcpy(h->face_path[f], path, n);
            h->face_path[f][n] = '\0';
        }
    }
    /* Symbol fallback faces (loaded once, deduplicated by path). */
    for (uint32_t s = 0; s < ML_SYM_FACES; s++) {
        const char *p = k_sym_paths[s];
        if (access(p, R_OK) != 0) continue;
        if (face_path_already_loaded(h, p, ML_TOTAL_FACES)) continue;
        uint32_t slot = ML_FACE_COUNT + s;
        void *face = NULL;
        if (h->ft.new_face(h->ft_library, p, 0, &face) == 0 && face) {
            h->faces[slot] = face;
            size_t n = strlen(p);
            if (n >= sizeof(h->face_path[slot])) n = sizeof(h->face_path[slot]) - 1u;
            memcpy(h->face_path[slot], p, n);
            h->face_path[slot][n] = '\0';
        }
    }
    return h->faces[0] != NULL;
}

/* -------------------------------------------------------------------------- */
/* UTF-8 + glyph cache                                                        */
/* -------------------------------------------------------------------------- */

/* Strict UTF-8 decoder: rejects overlong forms, surrogates and > U+10FFFF. */
static uint32_t utf8_next_decoded(const uint8_t *s, uint64_t len, uint64_t *pos) {
    uint64_t i = *pos;
    if (i >= len) return 0;
    uint8_t c = s[i];
    if (c < 0x80u) {
        *pos = i + 1u;
        return c;
    }
    uint32_t cp = 0;
    uint64_t need = 0;
    if ((c & 0xE0u) == 0xC0u) { cp = (uint32_t)(c & 0x1Fu); need = 1; if (cp < 2u) { *pos = i + 1u; return 0xFFFDu; } }
    else if ((c & 0xF0u) == 0xE0u) { cp = (uint32_t)(c & 0x0Fu); need = 2; }
    else if ((c & 0xF8u) == 0xF0u) { cp = (uint32_t)(c & 0x07u); need = 3; if (cp == 0u) { *pos = i + 1u; return 0xFFFDu; } }
    else {
        *pos = i + 1u;
        return 0xFFFDu;
    }
    if (i + need >= len) {
        /* Truncated sequence: consume one invalid byte. */
        *pos = i + 1u;
        return 0xFFFDu;
    }
    for (uint64_t k = 1; k <= need; k++) {
        uint8_t b = s[i + k];
        if ((b & 0xC0u) != 0x80u) {
            *pos = i + 1u;
            return 0xFFFDu;
        }
        cp = (cp << 6) | (uint32_t)(b & 0x3Fu);
    }
    if ((need == 1u && cp < 0x80u) || (need == 2u && cp < 0x800u) ||
        (need == 3u && cp < 0x10000u) || cp > 0x10FFFFu ||
        (cp >= 0xD800u && cp <= 0xDFFFu)) {
        *pos = i + 1u;
        return 0xFFFDu;
    }
    *pos = i + need + 1u;
    return cp;
}

static uint32_t quad_size_for(float size_px, uint32_t scale120) {
    double phys = (double)size_px * (double)(scale120 ? scale120 : 120u) / 120.0;
    if (!(phys > 0.0)) phys = 12.0;
    if (phys < 1.0) phys = 1.0;
    if (phys > 256.0) phys = 256.0;
    long q = lround(phys * 64.0);
    if (q < 64L) q = 64L;
    if (q > 16384L) q = 16384L;
    return (uint32_t)q;
}

static uint32_t glyph_hash(uint32_t cp, uint32_t size_q, uint8_t face, uint8_t fb) {
    uint32_t x = cp * 2654435761u;
    x ^= size_q * 40503u;
    x ^= (uint32_t)face * 2246822519u;
    x ^= (uint32_t)fb * 3266489917u;
    x ^= x >> 16;
    x *= 0x7feb352du;
    x ^= x >> 15;
    return x;
}

static void glyph_clear(MlHost *h) {
    memset(h->glyphs, 0, sizeof(h->glyphs));
    h->glyph_count = 0u;
    h->arena_used = 0u;
}

static MlGlyph *glyph_find_key(MlHost *h, uint32_t cp, uint32_t size_q, uint8_t face, uint8_t fb) {
    uint32_t idx = glyph_hash(cp, size_q, face, fb) & (ML_GLYPH_CAP - 1u);
    for (uint32_t n = 0; n < ML_GLYPH_CAP; n++) {
        MlGlyph *e = &h->glyphs[(idx + n) & (ML_GLYPH_CAP - 1u)];
        if (!e->valid) return NULL;
        if (e->cp == cp && e->size_q == size_q && e->face == face && e->fb == fb) return e;
    }
    return NULL;
}

static MlGlyph *glyph_insert(MlHost *h, uint32_t cp, uint32_t size_q, uint8_t face,
                             uint8_t src, uint8_t fb, uint32_t gid, int32_t advance_fx,
                             int16_t w, int16_t hgt, int16_t left, int16_t top,
                             uint16_t len, uint32_t off) {
    if (h->glyph_count >= ML_GLYPH_CAP) glyph_clear(h);
    uint32_t idx = glyph_hash(cp, size_q, face, fb) & (ML_GLYPH_CAP - 1u);
    for (uint32_t n = 0; n < ML_GLYPH_CAP; n++) {
        MlGlyph *e = &h->glyphs[(idx + n) & (ML_GLYPH_CAP - 1u)];
        if (!e->valid) {
            e->cp = cp;
            e->size_q = size_q;
            e->off = off;
            e->gid = gid;
            e->advance_fx = advance_fx;
            e->w = w;
            e->h = hgt;
            e->left = left;
            e->top = top;
            e->len = len;
            e->face = face;
            e->src = src;
            e->fb = fb;
            e->valid = 1u;
            h->glyph_count++;
            return e;
        }
    }
    return NULL;
}

static uint32_t storage_alloc(MlHost *h, uint32_t len) {
    if (h->glyph_count >= ML_GLYPH_CAP) {
        glyph_clear(h);
    }
    if (len == 0u) return 0u;
    if (len > ML_GLYPH_ARENA) return UINT32_MAX;
    if (h->arena_used + len > ML_GLYPH_ARENA) {
        glyph_clear(h);
    }
    uint32_t off = h->arena_used;
    h->arena_used += len;
    return off;
}

static MlGlyph *glyph_get(MlHost *h, uint32_t cp, uint32_t size_q, uint8_t face) {
    if (!h || !h->arena) return NULL;
    MlGlyph *found = glyph_find_key(h, cp, size_q, face, 0u);
    if (found) return found;
    found = glyph_find_key(h, cp, size_q, face, 1u);
    if (found) return found;

    if (!h->ft_library || !h->faces[0]) return NULL;

    /* Resolve source face: requested face, then primary, then symbols. */
    uint32_t src = 0u;
    unsigned int gid = 0u;
    void *ftface = NULL;
    uint32_t try_order[ML_FACE_COUNT + ML_TOTAL_FACES];
    uint32_t try_n = 0u;
    if (face < ML_FACE_COUNT && h->faces[face]) try_order[try_n++] = face;
    if (face != 0u && h->faces[0]) try_order[try_n++] = 0u;
    for (uint32_t s = ML_FACE_COUNT; s < ML_TOTAL_FACES; s++) {
        if (h->faces[s]) try_order[try_n++] = s;
    }
    /* Last resort: any loaded primary face. */
    for (uint32_t f = 0; f < ML_FACE_COUNT; f++) {
        if (h->faces[f] && f != face && f != 0u) try_order[try_n++] = f;
    }
    for (uint32_t t = 0; t < try_n; t++) {
        void *cand = h->faces[try_order[t]];
        if (!cand) continue;
        unsigned int g = h->ft.get_char_index(cand, cp);
        if (g != 0u) {
            ftface = cand;
            gid = g;
            src = try_order[t];
            break;
        }
    }
    if (!ftface || gid == 0u) return NULL;
    uint8_t fb = (src >= ML_FACE_COUNT) ? 1u : 0u;

    if (h->ft.set_char_size(ftface, 0, (long)size_q, 72u, 72u) != 0) return NULL;
    /* FT_LOAD_RENDER | FT_LOAD_TARGET_LIGHT */
    if (h->ft.load_glyph(ftface, gid, 4 | 0x10000) != 0) return NULL;

    MlFTFacePrefix *fp = (MlFTFacePrefix *)ftface;
    MlFTGlyphSlotPrefix *slot = (MlFTGlyphSlotPrefix *)fp->glyph;
    if (!slot) return NULL;
    int32_t adv = (int32_t)slot->advance.x;
    MlFTBitmap *bm = &slot->bitmap;
    int32_t bw = (int32_t)bm->width;
    int32_t bh = (int32_t)bm->rows;
    if (bw < 0 || bh < 0 || bw > 512 || bh > 512) return NULL;
    if (bw == 0 || bh == 0 || bm->pixel_mode != 2u || !bm->buffer) {
        return glyph_insert(h, cp, size_q, face, (uint8_t)src, fb, gid, adv,
                            0, 0, 0, 0, 0u, 0u);
    }
    uint32_t len = (uint32_t)(bw * bh);
    if (len > 65535u) return NULL;
    uint32_t off = storage_alloc(h, len);
    if (off == UINT32_MAX) return NULL;
    for (int32_t y = 0; y < bh; y++) {
        const uint8_t *row_src = bm->buffer + (size_t)y * (size_t)bm->pitch;
        memcpy(h->arena + off + (uint32_t)(y * bw), row_src, (size_t)bw);
    }
    return glyph_insert(h, cp, size_q, face, (uint8_t)src, fb, gid, adv,
                        (int16_t)bw, (int16_t)bh,
                        (int16_t)slot->bitmap_left, (int16_t)slot->bitmap_top,
                        (uint16_t)len, off);
}

/* -------------------------------------------------------------------------- */
/* Built-in 8x16 fallback bitmap font                                         */
/* -------------------------------------------------------------------------- */

static const uint8_t k_fallback_font[95][16] = {
    { 0x00u, 0x00u, 0x00u, 0x00u, 0x00u, 0x00u, 0x00u, 0x00u, 0x00u, 0x00u, 0x00u, 0x00u, 0x00u, 0x00u, 0x00u, 0x00u },
    { 0x00u, 0x00u, 0x00u, 0x00u, 0x08u, 0x08u, 0x08u, 0x08u, 0x08u, 0x08u, 0x08u, 0x00u, 0x08u, 0x08u, 0x00u, 0x00u },
    { 0x00u, 0x00u, 0x22u, 0x22u, 0x22u, 0x22u, 0x00u, 0x00u, 0x00u, 0x00u, 0x00u, 0x00u, 0x00u, 0x00u, 0x00u, 0x00u },
    { 0x00u, 0x00u, 0x00u, 0x00u, 0x12u, 0x12u, 0x12u, 0x7eu, 0x24u, 0x24u, 0x7eu, 0x48u, 0x48u, 0x48u, 0x00u, 0x00u },
    { 0x00u, 0x00u, 0x00u, 0x00u, 0x08u, 0x3eu, 0x49u, 0x48u, 0x38u, 0x0eu, 0x09u, 0x49u, 0x3eu, 0x08u, 0x00u, 0x00u },
    { 0x00u, 0x00u, 0x00u, 0x00u, 0x31u, 0x4au, 0x4au, 0x34u, 0x08u, 0x08u, 0x16u, 0x29u, 0x29u, 0x46u, 0x00u, 0x00u },
    { 0x00u, 0x00u, 0x00u, 0x00u, 0x1cu, 0x22u, 0x22u, 0x14u, 0x18u, 0x29u, 0x45u, 0x42u, 0x46u, 0x39u, 0x00u, 0x00u },
    { 0x00u, 0x00u, 0x08u, 0x08u, 0x08u, 0x08u, 0x00u, 0x00u, 0x00u, 0x00u, 0x00u, 0x00u, 0x00u, 0x00u, 0x00u, 0x00u },
    { 0x00u, 0x00u, 0x00u, 0x04u, 0x08u, 0x08u, 0x10u, 0x10u, 0x10u, 0x10u, 0x10u, 0x10u, 0x08u, 0x08u, 0x04u, 0x00u },
    { 0x00u, 0x00u, 0x00u, 0x20u, 0x10u, 0x10u, 0x08u, 0x08u, 0x08u, 0x08u, 0x08u, 0x08u, 0x10u, 0x10u, 0x20u, 0x00u },
    { 0x00u, 0x00u, 0x00u, 0x00u, 0x00u, 0x00u, 0x08u, 0x49u, 0x2au, 0x1cu, 0x2au, 0x49u, 0x08u, 0x00u, 0x00u, 0x00u },
    { 0x00u, 0x00u, 0x00u, 0x00u, 0x00u, 0x00u, 0x08u, 0x08u, 0x08u, 0x7fu, 0x08u, 0x08u, 0x08u, 0x00u, 0x00u, 0x00u },
    { 0x00u, 0x00u, 0x00u, 0x00u, 0x00u, 0x00u, 0x00u, 0x00u, 0x00u, 0x00u, 0x00u, 0x00u, 0x18u, 0x08u, 0x08u, 0x10u },
    { 0x00u, 0x00u, 0x00u, 0x00u, 0x00u, 0x00u, 0x00u, 0x00u, 0x00u, 0x3cu, 0x00u, 0x00u, 0x00u, 0x00u, 0x00u, 0x00u },
    { 0x00u, 0x00u, 0x00u, 0x00u, 0x00u, 0x00u, 0x00u, 0x00u, 0x00u, 0x00u, 0x00u, 0x00u, 0x18u, 0x18u, 0x00u, 0x00u },
    { 0x00u, 0x00u, 0x00u, 0x00u, 0x02u, 0x02u, 0x04u, 0x08u, 0x08u, 0x10u, 0x10u, 0x20u, 0x40u, 0x40u, 0x00u, 0x00u },
    { 0x00u, 0x00u, 0x00u, 0x00u, 0x18u, 0x24u, 0x42u, 0x46u, 0x4au, 0x52u, 0x62u, 0x42u, 0x24u, 0x18u, 0x00u, 0x00u },
    { 0x00u, 0x00u, 0x00u, 0x00u, 0x08u, 0x18u, 0x28u, 0x08u, 0x08u, 0x08u, 0x08u, 0x08u, 0x08u, 0x3eu, 0x00u, 0x00u },
    { 0x00u, 0x00u, 0x00u, 0x00u, 0x3cu, 0x42u, 0x42u, 0x02u, 0x0cu, 0x10u, 0x20u, 0x40u, 0x40u, 0x7eu, 0x00u, 0x00u },
    { 0x00u, 0x00u, 0x00u, 0x00u, 0x3cu, 0x42u, 0x42u, 0x02u, 0x1cu, 0x02u, 0x02u, 0x42u, 0x42u, 0x3cu, 0x00u, 0x00u },
    { 0x00u, 0x00u, 0x00u, 0x00u, 0x04u, 0x0cu, 0x14u, 0x24u, 0x44u, 0x44u, 0x7eu, 0x04u, 0x04u, 0x04u, 0x00u, 0x00u },
    { 0x00u, 0x00u, 0x00u, 0x00u, 0x7eu, 0x40u, 0x40u, 0x40u, 0x7cu, 0x02u, 0x02u, 0x02u, 0x42u, 0x3cu, 0x00u, 0x00u },
    { 0x00u, 0x00u, 0x00u, 0x00u, 0x1cu, 0x20u, 0x40u, 0x40u, 0x7cu, 0x42u, 0x42u, 0x42u, 0x42u, 0x3cu, 0x00u, 0x00u },
    { 0x00u, 0x00u, 0x00u, 0x00u, 0x7eu, 0x02u, 0x02u, 0x04u, 0x04u, 0x04u, 0x08u, 0x08u, 0x08u, 0x08u, 0x00u, 0x00u },
    { 0x00u, 0x00u, 0x00u, 0x00u, 0x3cu, 0x42u, 0x42u, 0x42u, 0x3cu, 0x42u, 0x42u, 0x42u, 0x42u, 0x3cu, 0x00u, 0x00u },
    { 0x00u, 0x00u, 0x00u, 0x00u, 0x3cu, 0x42u, 0x42u, 0x42u, 0x3eu, 0x02u, 0x02u, 0x02u, 0x04u, 0x38u, 0x00u, 0x00u },
    { 0x00u, 0x00u, 0x00u, 0x00u, 0x00u, 0x00u, 0x18u, 0x18u, 0x00u, 0x00u, 0x00u, 0x18u, 0x18u, 0x00u, 0x00u, 0x00u },
    { 0x00u, 0x00u, 0x00u, 0x00u, 0x00u, 0x00u, 0x18u, 0x18u, 0x00u, 0x00u, 0x00u, 0x18u, 0x08u, 0x08u, 0x10u, 0x00u },
    { 0x00u, 0x00u, 0x00u, 0x00u, 0x00u, 0x02u, 0x04u, 0x08u, 0x10u, 0x20u, 0x10u, 0x08u, 0x04u, 0x02u, 0x00u, 0x00u },
    { 0x00u, 0x00u, 0x00u, 0x00u, 0x00u, 0x00u, 0x00u, 0x7eu, 0x00u, 0x00u, 0x00u, 0x7eu, 0x00u, 0x00u, 0x00u, 0x00u },
    { 0x00u, 0x00u, 0x00u, 0x00u, 0x00u, 0x40u, 0x20u, 0x10u, 0x08u, 0x04u, 0x08u, 0x10u, 0x20u, 0x40u, 0x00u, 0x00u },
    { 0x00u, 0x00u, 0x00u, 0x00u, 0x3cu, 0x42u, 0x42u, 0x02u, 0x04u, 0x08u, 0x08u, 0x00u, 0x08u, 0x08u, 0x00u, 0x00u },
    { 0x00u, 0x00u, 0x00u, 0x00u, 0x1cu, 0x22u, 0x4au, 0x56u, 0x52u, 0x52u, 0x52u, 0x4eu, 0x20u, 0x1eu, 0x00u, 0x00u },
    { 0x00u, 0x00u, 0x00u, 0x00u, 0x18u, 0x24u, 0x24u, 0x42u, 0x42u, 0x7eu, 0x42u, 0x42u, 0x42u, 0x42u, 0x00u, 0x00u },
    { 0x00u, 0x00u, 0x00u, 0x00u, 0x7cu, 0x42u, 0x42u, 0x42u, 0x7cu, 0x42u, 0x42u, 0x42u, 0x42u, 0x7cu, 0x00u, 0x00u },
    { 0x00u, 0x00u, 0x00u, 0x00u, 0x3cu, 0x42u, 0x42u, 0x40u, 0x40u, 0x40u, 0x40u, 0x42u, 0x42u, 0x3cu, 0x00u, 0x00u },
    { 0x00u, 0x00u, 0x00u, 0x00u, 0x78u, 0x44u, 0x42u, 0x42u, 0x42u, 0x42u, 0x42u, 0x42u, 0x44u, 0x78u, 0x00u, 0x00u },
    { 0x00u, 0x00u, 0x00u, 0x00u, 0x7eu, 0x40u, 0x40u, 0x40u, 0x7cu, 0x40u, 0x40u, 0x40u, 0x40u, 0x7eu, 0x00u, 0x00u },
    { 0x00u, 0x00u, 0x00u, 0x00u, 0x7eu, 0x40u, 0x40u, 0x40u, 0x7cu, 0x40u, 0x40u, 0x40u, 0x40u, 0x40u, 0x00u, 0x00u },
    { 0x00u, 0x00u, 0x00u, 0x00u, 0x3cu, 0x42u, 0x42u, 0x40u, 0x40u, 0x4eu, 0x42u, 0x42u, 0x46u, 0x3au, 0x00u, 0x00u },
    { 0x00u, 0x00u, 0x00u, 0x00u, 0x42u, 0x42u, 0x42u, 0x42u, 0x7eu, 0x42u, 0x42u, 0x42u, 0x42u, 0x42u, 0x00u, 0x00u },
    { 0x00u, 0x00u, 0x00u, 0x00u, 0x3eu, 0x08u, 0x08u, 0x08u, 0x08u, 0x08u, 0x08u, 0x08u, 0x08u, 0x3eu, 0x00u, 0x00u },
    { 0x00u, 0x00u, 0x00u, 0x00u, 0x1fu, 0x04u, 0x04u, 0x04u, 0x04u, 0x04u, 0x04u, 0x44u, 0x44u, 0x38u, 0x00u, 0x00u },
    { 0x00u, 0x00u, 0x00u, 0x00u, 0x42u, 0x44u, 0x48u, 0x50u, 0x60u, 0x60u, 0x50u, 0x48u, 0x44u, 0x42u, 0x00u, 0x00u },
    { 0x00u, 0x00u, 0x00u, 0x00u, 0x40u, 0x40u, 0x40u, 0x40u, 0x40u, 0x40u, 0x40u, 0x40u, 0x40u, 0x7eu, 0x00u, 0x00u },
    { 0x00u, 0x00u, 0x00u, 0x00u, 0x42u, 0x42u, 0x66u, 0x66u, 0x5au, 0x5au, 0x42u, 0x42u, 0x42u, 0x42u, 0x00u, 0x00u },
    { 0x00u, 0x00u, 0x00u, 0x00u, 0x42u, 0x62u, 0x62u, 0x52u, 0x52u, 0x4au, 0x4au, 0x46u, 0x46u, 0x42u, 0x00u, 0x00u },
    { 0x00u, 0x00u, 0x00u, 0x00u, 0x3cu, 0x42u, 0x42u, 0x42u, 0x42u, 0x42u, 0x42u, 0x42u, 0x42u, 0x3cu, 0x00u, 0x00u },
    { 0x00u, 0x00u, 0x00u, 0x00u, 0x7cu, 0x42u, 0x42u, 0x42u, 0x7cu, 0x40u, 0x40u, 0x40u, 0x40u, 0x40u, 0x00u, 0x00u },
    { 0x00u, 0x00u, 0x00u, 0x00u, 0x3cu, 0x42u, 0x42u, 0x42u, 0x42u, 0x42u, 0x42u, 0x5au, 0x66u, 0x3cu, 0x03u, 0x00u },
    { 0x00u, 0x00u, 0x00u, 0x00u, 0x7cu, 0x42u, 0x42u, 0x42u, 0x7cu, 0x48u, 0x44u, 0x44u, 0x42u, 0x42u, 0x00u, 0x00u },
    { 0x00u, 0x00u, 0x00u, 0x00u, 0x3cu, 0x42u, 0x42u, 0x40u, 0x30u, 0x0cu, 0x02u, 0x42u, 0x42u, 0x3cu, 0x00u, 0x00u },
    { 0x00u, 0x00u, 0x00u, 0x00u, 0x7fu, 0x08u, 0x08u, 0x08u, 0x08u, 0x08u, 0x08u, 0x08u, 0x08u, 0x08u, 0x00u, 0x00u },
    { 0x00u, 0x00u, 0x00u, 0x00u, 0x42u, 0x42u, 0x42u, 0x42u, 0x42u, 0x42u, 0x42u, 0x42u, 0x42u, 0x3cu, 0x00u, 0x00u },
    { 0x00u, 0x00u, 0x00u, 0x00u, 0x41u, 0x41u, 0x41u, 0x22u, 0x22u, 0x22u, 0x14u, 0x14u, 0x08u, 0x08u, 0x00u, 0x00u },
    { 0x00u, 0x00u, 0x00u, 0x00u, 0x42u, 0x42u, 0x42u, 0x42u, 0x5au, 0x5au, 0x66u, 0x66u, 0x42u, 0x42u, 0x00u, 0x00u },
    { 0x00u, 0x00u, 0x00u, 0x00u, 0x42u, 0x42u, 0x24u, 0x24u, 0x18u, 0x18u, 0x24u, 0x24u, 0x42u, 0x42u, 0x00u, 0x00u },
    { 0x00u, 0x00u, 0x00u, 0x00u, 0x41u, 0x41u, 0x22u, 0x22u, 0x14u, 0x08u, 0x08u, 0x08u, 0x08u, 0x08u, 0x00u, 0x00u },
    { 0x00u, 0x00u, 0x00u, 0x00u, 0x7eu, 0x02u, 0x02u, 0x04u, 0x08u, 0x10u, 0x20u, 0x40u, 0x40u, 0x7eu, 0x00u, 0x00u },
    { 0x00u, 0x00u, 0x00u, 0x0eu, 0x08u, 0x08u, 0x08u, 0x08u, 0x08u, 0x08u, 0x08u, 0x08u, 0x08u, 0x08u, 0x0eu, 0x00u },
    { 0x00u, 0x00u, 0x00u, 0x00u, 0x40u, 0x40u, 0x20u, 0x10u, 0x10u, 0x08u, 0x08u, 0x04u, 0x02u, 0x02u, 0x00u, 0x00u },
    { 0x00u, 0x00u, 0x00u, 0x70u, 0x10u, 0x10u, 0x10u, 0x10u, 0x10u, 0x10u, 0x10u, 0x10u, 0x10u, 0x10u, 0x70u, 0x00u },
    { 0x00u, 0x00u, 0x18u, 0x24u, 0x42u, 0x00u, 0x00u, 0x00u, 0x00u, 0x00u, 0x00u, 0x00u, 0x00u, 0x00u, 0x00u, 0x00u },
    { 0x00u, 0x00u, 0x00u, 0x00u, 0x00u, 0x00u, 0x00u, 0x00u, 0x00u, 0x00u, 0x00u, 0x00u, 0x00u, 0x00u, 0x7fu, 0x00u },
    { 0x00u, 0x20u, 0x10u, 0x08u, 0x00u, 0x00u, 0x00u, 0x00u, 0x00u, 0x00u, 0x00u, 0x00u, 0x00u, 0x00u, 0x00u, 0x00u },
    { 0x00u, 0x00u, 0x00u, 0x00u, 0x00u, 0x00u, 0x3cu, 0x42u, 0x02u, 0x3eu, 0x42u, 0x42u, 0x46u, 0x3au, 0x00u, 0x00u },
    { 0x00u, 0x00u, 0x00u, 0x40u, 0x40u, 0x40u, 0x5cu, 0x62u, 0x42u, 0x42u, 0x42u, 0x42u, 0x62u, 0x5cu, 0x00u, 0x00u },
    { 0x00u, 0x00u, 0x00u, 0x00u, 0x00u, 0x00u, 0x3cu, 0x42u, 0x40u, 0x40u, 0x40u, 0x40u, 0x42u, 0x3cu, 0x00u, 0x00u },
    { 0x00u, 0x00u, 0x00u, 0x02u, 0x02u, 0x02u, 0x3au, 0x46u, 0x42u, 0x42u, 0x42u, 0x42u, 0x46u, 0x3au, 0x00u, 0x00u },
    { 0x00u, 0x00u, 0x00u, 0x00u, 0x00u, 0x00u, 0x3cu, 0x42u, 0x42u, 0x7eu, 0x40u, 0x40u, 0x42u, 0x3cu, 0x00u, 0x00u },
    { 0x00u, 0x00u, 0x00u, 0x0cu, 0x10u, 0x10u, 0x10u, 0x7cu, 0x10u, 0x10u, 0x10u, 0x10u, 0x10u, 0x10u, 0x00u, 0x00u },
    { 0x00u, 0x00u, 0x00u, 0x00u, 0x00u, 0x02u, 0x3au, 0x44u, 0x44u, 0x44u, 0x38u, 0x20u, 0x3cu, 0x42u, 0x42u, 0x3cu },
    { 0x00u, 0x00u, 0x00u, 0x40u, 0x40u, 0x40u, 0x5cu, 0x62u, 0x42u, 0x42u, 0x42u, 0x42u, 0x42u, 0x42u, 0x00u, 0x00u },
    { 0x00u, 0x00u, 0x00u, 0x08u, 0x08u, 0x00u, 0x18u, 0x08u, 0x08u, 0x08u, 0x08u, 0x08u, 0x08u, 0x3eu, 0x00u, 0x00u },
    { 0x00u, 0x00u, 0x00u, 0x04u, 0x04u, 0x00u, 0x0cu, 0x04u, 0x04u, 0x04u, 0x04u, 0x04u, 0x04u, 0x04u, 0x48u, 0x30u },
    { 0x00u, 0x00u, 0x00u, 0x40u, 0x40u, 0x40u, 0x44u, 0x48u, 0x50u, 0x60u, 0x50u, 0x48u, 0x44u, 0x42u, 0x00u, 0x00u },
    { 0x00u, 0x00u, 0x00u, 0x18u, 0x08u, 0x08u, 0x08u, 0x08u, 0x08u, 0x08u, 0x08u, 0x08u, 0x08u, 0x3eu, 0x00u, 0x00u },
    { 0x00u, 0x00u, 0x00u, 0x00u, 0x00u, 0x00u, 0x76u, 0x49u, 0x49u, 0x49u, 0x49u, 0x49u, 0x49u, 0x49u, 0x00u, 0x00u },
    { 0x00u, 0x00u, 0x00u, 0x00u, 0x00u, 0x00u, 0x5cu, 0x62u, 0x42u, 0x42u, 0x42u, 0x42u, 0x42u, 0x42u, 0x00u, 0x00u },
    { 0x00u, 0x00u, 0x00u, 0x00u, 0x00u, 0x00u, 0x3cu, 0x42u, 0x42u, 0x42u, 0x42u, 0x42u, 0x42u, 0x3cu, 0x00u, 0x00u },
    { 0x00u, 0x00u, 0x00u, 0x00u, 0x00u, 0x00u, 0x5cu, 0x62u, 0x42u, 0x42u, 0x42u, 0x42u, 0x62u, 0x5cu, 0x40u, 0x40u },
    { 0x00u, 0x00u, 0x00u, 0x00u, 0x00u, 0x00u, 0x3au, 0x46u, 0x42u, 0x42u, 0x42u, 0x42u, 0x46u, 0x3au, 0x02u, 0x02u },
    { 0x00u, 0x00u, 0x00u, 0x00u, 0x00u, 0x00u, 0x5cu, 0x62u, 0x42u, 0x40u, 0x40u, 0x40u, 0x40u, 0x40u, 0x00u, 0x00u },
    { 0x00u, 0x00u, 0x00u, 0x00u, 0x00u, 0x00u, 0x3cu, 0x42u, 0x40u, 0x30u, 0x0cu, 0x02u, 0x42u, 0x3cu, 0x00u, 0x00u },
    { 0x00u, 0x00u, 0x00u, 0x00u, 0x10u, 0x10u, 0x10u, 0x7cu, 0x10u, 0x10u, 0x10u, 0x10u, 0x10u, 0x0cu, 0x00u, 0x00u },
    { 0x00u, 0x00u, 0x00u, 0x00u, 0x00u, 0x00u, 0x42u, 0x42u, 0x42u, 0x42u, 0x42u, 0x42u, 0x46u, 0x3au, 0x00u, 0x00u },
    { 0x00u, 0x00u, 0x00u, 0x00u, 0x00u, 0x00u, 0x42u, 0x42u, 0x42u, 0x24u, 0x24u, 0x24u, 0x18u, 0x18u, 0x00u, 0x00u },
    { 0x00u, 0x00u, 0x00u, 0x00u, 0x00u, 0x00u, 0x41u, 0x49u, 0x49u, 0x49u, 0x49u, 0x49u, 0x49u, 0x36u, 0x00u, 0x00u },
    { 0x00u, 0x00u, 0x00u, 0x00u, 0x00u, 0x00u, 0x42u, 0x42u, 0x24u, 0x18u, 0x18u, 0x24u, 0x42u, 0x42u, 0x00u, 0x00u },
    { 0x00u, 0x00u, 0x00u, 0x00u, 0x00u, 0x00u, 0x42u, 0x42u, 0x42u, 0x42u, 0x42u, 0x26u, 0x1au, 0x02u, 0x02u, 0x3cu },
    { 0x00u, 0x00u, 0x00u, 0x00u, 0x00u, 0x00u, 0x7eu, 0x02u, 0x04u, 0x08u, 0x10u, 0x20u, 0x40u, 0x7eu, 0x00u, 0x00u },
    { 0x00u, 0x00u, 0x00u, 0x0cu, 0x10u, 0x10u, 0x08u, 0x08u, 0x10u, 0x20u, 0x10u, 0x08u, 0x08u, 0x10u, 0x10u, 0x0cu },
    { 0x00u, 0x00u, 0x08u, 0x08u, 0x08u, 0x08u, 0x08u, 0x08u, 0x08u, 0x08u, 0x08u, 0x08u, 0x08u, 0x08u, 0x08u, 0x08u },
    { 0x00u, 0x00u, 0x00u, 0x30u, 0x08u, 0x08u, 0x10u, 0x10u, 0x08u, 0x04u, 0x08u, 0x10u, 0x10u, 0x08u, 0x08u, 0x30u },
    { 0x00u, 0x00u, 0x00u, 0x31u, 0x49u, 0x46u, 0x00u, 0x00u, 0x00u, 0x00u, 0x00u, 0x00u, 0x00u, 0x00u, 0x00u, 0x00u },
};

static uint32_t fallback_advance_q(uint32_t size_q) {
    uint32_t adv = (size_q + 64u) / 128u; /* ~0.5 em, in physical pixels */
    if (adv < 1u) adv = 1u;
    return adv;
}

static void draw_fallback_glyph(MlHost *h, uint32_t cp, int32_t *pen_fx, int32_t baseline,
                                uint32_t size_q, uint32_t fg) {
    uint32_t adv = fallback_advance_q(size_q);
    int32_t adv_fx = (int32_t)(adv * 64u);
    uint32_t sa = fg >> 24;
    int32_t x = *pen_fx >> 6;
    if (sa != 0u) {
        uint32_t sr = (fg >> 16) & 255u;
        uint32_t sg = (fg >> 8) & 255u;
        uint32_t sb = fg & 255u;
        MlRect clip = clip_current(h);
        if (cp < 32u || cp > 126u) {
            if (cp == '\n' || cp == '\r') {
                *pen_fx += adv_fx;
                return;
            }
            /* Explicit tofu box for symbols no loaded face covers. */
            int32_t bw = (int32_t)adv;
            int32_t bh = (int32_t)(size_q / 64u);
            if (bw < 2) bw = 2;
            if (bh < 2) bh = 2;
            int32_t bx = x + 1;
            int32_t by = baseline - bh;
            int32_t thick = (int32_t)((uint32_t)bh / 12u);
            if (thick < 1) thick = 1;
            for (int32_t dy = 0; dy < bh; dy++) {
                int32_t py = by + dy;
                if (py < clip.y || py >= clip.y + clip.h) continue;
                if (py < 0 || py >= (int32_t)h->bh) continue;
                uint32_t *row = h->pixels + (size_t)py * (size_t)h->bw;
                for (int32_t dx = 0; dx < bw; dx++) {
                    int edge = (dx < thick || dx >= bw - thick ||
                                dy < thick || dy >= bh - thick);
                    if (!edge) continue;
                    int32_t px = bx + dx;
                    if (px < clip.x || px >= clip.x + clip.w) continue;
                    if (px < 0 || px >= (int32_t)h->bw) continue;
                    row[px] = blend_pixel(row[px], sr, sg, sb, sa);
                }
            }
            *pen_fx += adv_fx;
            return;
        }
        const uint8_t *glyph = k_fallback_font[cp - 32u];
        int32_t gw = (int32_t)adv;
        int32_t gh = (int32_t)(size_q / 64u);
        if (gh < 1) gh = 1;
        int32_t y = baseline - (int32_t)(((int64_t)gh * 14 + 8) / 16); /* bitmap baseline is row 14 */
        if (clip.w > 0 && clip.h > 0) {
            for (int32_t dy = 0; dy < gh; dy++) {
                int32_t sy = (int32_t)(((int64_t)dy * 16) / gh);
                if (sy < 0) sy = 0;
                if (sy > 15) sy = 15;
                uint8_t rowbits = glyph[sy];
                int32_t py = y + dy;
                if (py < clip.y || py >= clip.y + clip.h) continue;
                if (py < 0 || py >= (int32_t)h->bh) continue;
                uint32_t *row = h->pixels + (size_t)py * (size_t)h->bw;
                for (int32_t dx = 0; dx < gw; dx++) {
                    int32_t sx = (int32_t)(((int64_t)dx * 8) / gw);
                    if (sx < 0) sx = 0;
                    if (sx > 7) sx = 7;
                    if ((rowbits & (0x80u >> sx)) == 0u) continue;
                    int32_t px = x + dx;
                    if (px < clip.x || px >= clip.x + clip.w) continue;
                    if (px < 0 || px >= (int32_t)h->bw) continue;
                    row[px] = blend_pixel(row[px], sr, sg, sb, sa);
                }
            }
        }
    }
    *pen_fx += adv_fx;
}

/* -------------------------------------------------------------------------- */
/* Text measurement / draw / hit-test (shared advance logic)                  */
/* -------------------------------------------------------------------------- */

/* Apply kerning between previous and current glyph; returns kerned delta fx. */
static int32_t text_kern_fx(MlHost *h, const MlGlyph *prev, const MlGlyph *cur) {
    if (!h || !prev || !cur) return 0;
    if (prev->src != cur->src) return 0;
    if (!prev->gid || !cur->gid) return 0;
    if (!h->ft.get_kerning) return 0;
    if (prev->src >= ML_TOTAL_FACES) return 0;
    void *ftface = h->faces[prev->src];
    if (!ftface) return 0;
    long vec[2] = { 0, 0 };
    if (h->ft.get_kerning(ftface, prev->gid, cur->gid, 0u, vec) != 0) return 0;
    return (int32_t)vec[0];
}

static int64_t text_advance_fx(MlHost *h, const uint8_t *utf8, uint64_t len,
                               uint32_t size_q, uint8_t face, int use_ft) {
    int64_t pen = 0;
    uint64_t pos = 0;
    const MlGlyph *prev = NULL;
    uint32_t fb_adv_fx = (uint32_t)fallback_advance_q(size_q) * 64u;
    while (pos < len) {
        uint32_t cp = utf8_next_decoded(utf8, len, &pos);
        if (cp == '\n' || cp == '\r') {
            prev = NULL;
            continue;
        }
        if (cp == 0u) break;
        const MlGlyph *g = use_ft ? glyph_get(h, cp, size_q, face) : NULL;
        if (g) {
            pen += text_kern_fx(h, prev, g);
            pen += g->advance_fx;
            prev = g;
        } else {
            pen += (int64_t)fb_adv_fx;
            prev = NULL;
        }
    }
    return pen;
}

static int32_t fx_to_logical(int64_t pen_fx, uint32_t scale120) {
    if (scale120 == 0u) scale120 = 120u;
    double px = ((double)pen_fx / 64.0) * 120.0 / (double)scale120;
    long v = lround(px);
    if (v > INT32_MAX) v = INT32_MAX;
    if (v < 0) v = 0;
    return (int32_t)v;
}

/* -------------------------------------------------------------------------- */
/* Public API                                                                 */
/* -------------------------------------------------------------------------- */

int32_t ml_host_has_display(void) {
    const char *sock = getenv("WAYLAND_SOCKET");
    if (sock && sock[0] != '\0') return 1;

    const char *disp = getenv("WAYLAND_DISPLAY");
    if (disp && disp[0] == '/') return access(disp, R_OK | W_OK) == 0 ? 1 : 0;

    const char *dir = getenv("XDG_RUNTIME_DIR");
    if (!dir || dir[0] == '\0') return 0;
    const char *name = (disp && disp[0] != '\0') ? disp : "wayland-0";
    size_t dl = strlen(dir);
    size_t nl = strlen(name);
    if (dl + 1u + nl + 1u > 512u) return 0;
    char path[512];
    memcpy(path, dir, dl);
    path[dl] = '/';
    memcpy(path + dl + 1u, name, nl + 1u);
    return access(path, R_OK | W_OK) == 0 ? 1 : 0;
}

static void host_cleanup(MlHost *h) {
    if (!h) return;
    if (h->dpy) {
        if (!h->dead) {
            if (h->cursor_dev)
                proxy_destroy_req(h, (struct wl_proxy *)h->cursor_dev, CURSOR_DEV_DESTROY);
            if (h->cursor_mgr)
                proxy_destroy_req(h, (struct wl_proxy *)h->cursor_mgr, CURSOR_MGR_DESTROY);
            if (h->data_source)
                proxy_destroy_req(h, (struct wl_proxy *)h->data_source, DATA_SOURCE_DESTROY);
            if (h->sel_offer)
                proxy_destroy_req(h, (struct wl_proxy *)h->sel_offer, DATA_OFFER_DESTROY);
            if (h->data_dev) {
                if (h->wl.proxy_get_version((struct wl_proxy *)h->data_dev) >= 2u)
                    proxy_destroy_req(h, (struct wl_proxy *)h->data_dev, DATA_DEVICE_RELEASE);
                else
                    h->wl.proxy_destroy((struct wl_proxy *)h->data_dev);
            }
            if (h->data_mgr)
                h->wl.proxy_destroy((struct wl_proxy *)h->data_mgr);
            if (h->frac)
                proxy_destroy_req(h, (struct wl_proxy *)h->frac, FRAC_DESTROY);
            if (h->frac_mgr)
                proxy_destroy_req(h, (struct wl_proxy *)h->frac_mgr, FRAC_MGR_DESTROY);
            if (h->viewport)
                proxy_destroy_req(h, (struct wl_proxy *)h->viewport, VIEWPORT_DESTROY);
            if (h->viewporter)
                proxy_destroy_req(h, (struct wl_proxy *)h->viewporter, VIEWPORTER_DESTROY);
            if (h->output) {
                if (h->wl.proxy_get_version((struct wl_proxy *)h->output) >= 3u)
                    proxy_destroy_req(h, (struct wl_proxy *)h->output, 0u /* release */);
                else
                    h->wl.proxy_destroy((struct wl_proxy *)h->output);
                h->output = NULL;
            }
            if (h->ptr) {
                if (h->wl.proxy_get_version((struct wl_proxy *)h->ptr) >= 3u)
                    proxy_destroy_req(h, (struct wl_proxy *)h->ptr, WL_POINTER_RELEASE);
                else
                    h->wl.proxy_destroy((struct wl_proxy *)h->ptr);
                h->ptr = NULL;
            }
            if (h->kbd) {
                if (h->wl.proxy_get_version((struct wl_proxy *)h->kbd) >= 3u)
                    proxy_destroy_req(h, (struct wl_proxy *)h->kbd, WL_KEYBOARD_RELEASE);
                else
                    h->wl.proxy_destroy((struct wl_proxy *)h->kbd);
                h->kbd = NULL;
            }
            if (h->deco) proxy_destroy_req(h, (struct wl_proxy *)h->deco, ZXDG_TOPLEVEL_DECORATION_DESTROY);
            if (h->xdg_top) proxy_destroy_req(h, (struct wl_proxy *)h->xdg_top, XDG_TOPLEVEL_DESTROY);
            if (h->xdg_surf) proxy_destroy_req(h, (struct wl_proxy *)h->xdg_surf, XDG_SURFACE_DESTROY);
            if (h->surface) proxy_destroy_req(h, (struct wl_proxy *)h->surface, WL_SURFACE_DESTROY);
            for (int i = 0; i < ML_BUF_SLOTS; i++) {
                if (h->bufs[i].buffer) {
                    proxy_destroy_req(h, (struct wl_proxy *)h->bufs[i].buffer, WL_BUFFER_DESTROY);
                    h->bufs[i].buffer = NULL;
                }
            }
            if (h->deco_mgr) proxy_destroy_req(h, (struct wl_proxy *)h->deco_mgr, ZXDG_DECORATION_MANAGER_DESTROY);
            if (h->wm_base) proxy_destroy_req(h, (struct wl_proxy *)h->wm_base, XDG_WM_BASE_DESTROY);
            if (h->seat) {
                if (h->wl.proxy_get_version((struct wl_proxy *)h->seat) >= 5u)
                    proxy_destroy_req(h, (struct wl_proxy *)h->seat, WL_SEAT_RELEASE);
                else
                    h->wl.proxy_destroy((struct wl_proxy *)h->seat);
                h->seat = NULL;
            }
            if (h->shm) h->wl.proxy_destroy((struct wl_proxy *)h->shm);
            if (h->comp) h->wl.proxy_destroy((struct wl_proxy *)h->comp);
            if (h->registry) h->wl.proxy_destroy((struct wl_proxy *)h->registry);
            (void)h->wl.display_flush(h->dpy);
        }
        h->wl.display_disconnect(h->dpy);
    }
    for (int i = 0; i < ML_BUF_SLOTS; i++) {
        if (h->bufs[i].map) {
            munmap(h->bufs[i].map, h->bufs[i].size);
            h->bufs[i].map = NULL;
        }
        h->bufs[i].buffer = NULL;
    }
    if (h->pixels && !h->bufs[0].map && !h->bufs[1].map) {
        /* pixels may point into a buffer map (already unmapped) or a test
           canvas owned by the caller; never free test canvas memory here. */
        h->pixels = NULL;
    }

    if (h->compose_state && h->xkb.compose_state_unref)
        h->xkb.compose_state_unref(h->compose_state);
    if (h->compose_table && h->xkb.compose_table_unref && h->compose_table)
        h->xkb.compose_table_unref(h->compose_table);
    if (h->xkb_state && h->xkb.state_unref) h->xkb.state_unref(h->xkb_state);
    if (h->xkb_map && h->xkb.keymap_unref) h->xkb.keymap_unref(h->xkb_map);
    if (h->xkb_ctx && h->xkb.context_unref) h->xkb.context_unref(h->xkb_ctx);
    if (h->xkb_lib) dlclose(h->xkb_lib);

    if (h->ft_library && h->ft.done_freetype) {
        for (uint32_t f = 0; f < ML_TOTAL_FACES; f++) {
            if (h->faces[f] && h->ft.done_face) h->ft.done_face(h->faces[f]);
        }
        h->ft.done_freetype(h->ft_library);
    }
    if (h->ft_lib) dlclose(h->ft_lib);
    free(h->clip_data);
    free(h->arena);
    if (h->wl_lib) dlclose(h->wl_lib);
    free(h);
}

uint64_t ml_host_open(uint32_t w, uint32_t h, const uint8_t *title, uint64_t title_len) {
    if (!ml_host_has_display()) return 0;

    MlHost *host = (MlHost *)calloc(1, sizeof(MlHost));
    if (!host) return 0;
    host->w = clamp_dim(w, 800u);
    host->h = clamp_dim(h, 600u);
    host->scale120 = 120u;
    host->output_scale = 1u;
    host->cur_buf = -1;
    host->clip_depth = 1;
    host->clips[0].x = 0;
    host->clips[0].y = 0;
    host->clips[0].w = (int32_t)host->w;
    host->clips[0].h = (int32_t)host->h;

    size_t tn = 0;
    if (title && title_len > 0u) {
        tn = (size_t)title_len;
        if (tn > sizeof(host->title) - 1u) tn = sizeof(host->title) - 1u;
        memcpy(host->title, title, tn);
    } else {
        const char *def = "Marklight";
        tn = strlen(def);
        memcpy(host->title, def, tn);
    }
    host->title[tn] = '\0';

    if (!load_wayland(host)) goto fail;
    (void)load_xkb(host); /* optional: input degrades gracefully without xkb */

    host->dpy = host->wl.display_connect(NULL);
    if (!host->dpy) goto fail;

    host->registry = (struct wl_registry *)host->wl.proxy_marshal_flags(
        (struct wl_proxy *)host->dpy, WL_DISPLAY_GET_REGISTRY, host->if_registry,
        host->wl.proxy_get_version((struct wl_proxy *)host->dpy), 0u, NULL);
    if (!host->registry) goto fail;
    if (host->wl.proxy_add_listener((struct wl_proxy *)host->registry,
                                    &k_registry_listener, host) < 0) goto fail;
    if (host->wl.display_roundtrip(host->dpy) < 0) goto fail;
    if (host->wl.display_roundtrip(host->dpy) < 0) goto fail;
    if (!host->comp || !host->shm || !host->wm_base) goto fail;

    host->surface = (struct wl_surface *)new_proxy(host, (struct wl_proxy *)host->comp,
                                                   WL_COMPOSITOR_CREATE_SURFACE, host->if_surface);
    if (!host->surface) goto fail;
    if (host->wl.proxy_add_listener((struct wl_proxy *)host->surface,
                                    &k_surface_listener, host) < 0) goto fail;

    if (host->frac_mgr) {
        uint32_t fver = host->wl.proxy_get_version((struct wl_proxy *)host->frac_mgr);
        host->frac = (struct wp_fractional_scale_v1 *)host->wl.proxy_marshal_flags(
            (struct wl_proxy *)host->frac_mgr, FRAC_MGR_GET_FRACTIONAL_SCALE,
            &wp_fractional_scale_v1_interface, fver, 0u, NULL, host->surface);
        if (host->frac)
            (void)host->wl.proxy_add_listener((struct wl_proxy *)host->frac, &k_frac_listener, host);
    }
    if (host->viewporter) {
        uint32_t vver = host->wl.proxy_get_version((struct wl_proxy *)host->viewporter);
        host->viewport = (struct wp_viewport *)host->wl.proxy_marshal_flags(
            (struct wl_proxy *)host->viewporter, VIEWPORTER_GET_VIEWPORT,
            &wp_viewport_interface, vver, 0u, NULL, host->surface);
    }

    host->xdg_surf = (struct xdg_surface *)host->wl.proxy_marshal_flags(
        (struct wl_proxy *)host->wm_base, XDG_WM_BASE_GET_XDG_SURFACE, &xdg_surface_interface,
        host->wl.proxy_get_version((struct wl_proxy *)host->wm_base), 0u,
        NULL, host->surface);
    if (!host->xdg_surf) goto fail;
    if (host->wl.proxy_add_listener((struct wl_proxy *)host->xdg_surf,
                                    &k_xdg_surface_listener, host) < 0) goto fail;

    host->xdg_top = (struct xdg_toplevel *)new_proxy(host, (struct wl_proxy *)host->xdg_surf,
                                                     XDG_SURFACE_GET_TOPLEVEL, &xdg_toplevel_interface);
    if (!host->xdg_top) goto fail;
    if (host->wl.proxy_add_listener((struct wl_proxy *)host->xdg_top,
                                    &k_toplevel_listener, host) < 0) goto fail;

    {
        uint32_t tver = host->wl.proxy_get_version((struct wl_proxy *)host->xdg_top);
        (void)host->wl.proxy_marshal_flags((struct wl_proxy *)host->xdg_top,
                                           XDG_TOPLEVEL_SET_TITLE, NULL, tver, 0u, host->title);
        (void)host->wl.proxy_marshal_flags((struct wl_proxy *)host->xdg_top,
                                           XDG_TOPLEVEL_SET_APP_ID, NULL, tver, 0u, "marklight");
    }

    if (host->deco_mgr) {
        host->deco = (struct zxdg_toplevel_decoration_v1 *)host->wl.proxy_marshal_flags(
            (struct wl_proxy *)host->deco_mgr, ZXDG_DECORATION_MANAGER_GET_TOPLEVEL_DECORATION,
            &zxdg_toplevel_decoration_v1_interface,
            host->wl.proxy_get_version((struct wl_proxy *)host->deco_mgr), 0u,
            NULL, host->xdg_top);
        if (host->deco) {
            (void)host->wl.proxy_add_listener((struct wl_proxy *)host->deco,
                                              &k_deco_listener, host);
            uint32_t dver = host->wl.proxy_get_version((struct wl_proxy *)host->deco);
            (void)host->wl.proxy_marshal_flags((struct wl_proxy *)host->deco,
                                               ZXDG_TOPLEVEL_DECORATION_SET_MODE, NULL, dver, 0u,
                                               ZXDG_TOPLEVEL_DECORATION_MODE_SERVER_SIDE);
        }
    }

    /* Initial commit without a buffer; Hyprland answers with configure. */
    (void)proxy_marshal(host, (struct wl_proxy *)host->surface, WL_SURFACE_COMMIT);

    for (int i = 0; i < 4 && !host->configured; i++) {
        if (host->wl.display_roundtrip(host->dpy) < 0) goto fail;
    }
    if (!host->configured) goto fail;

    host->clip_depth = 1;
    host->clips[0].x = 0;
    host->clips[0].y = 0;
    host->clips[0].w = (int32_t)host->w;
    host->clips[0].h = (int32_t)host->h;
    host->ready = 1;
    return (uint64_t)(uintptr_t)host;

fail:
    host_cleanup(host);
    return 0;
}

void ml_host_close(uint64_t host) {
    if (!host) return;
    MlHost *h = (MlHost *)(uintptr_t)host;
    host_cleanup(h);
}

uint32_t ml_host_width(uint64_t host) {
    MlHost *h = (MlHost *)(uintptr_t)host;
    return h ? h->w : 0u;
}

uint32_t ml_host_height(uint64_t host) {
    MlHost *h = (MlHost *)(uintptr_t)host;
    return h ? h->h : 0u;
}

uint32_t ml_host_scale120(uint64_t host) {
    MlHost *h = (MlHost *)(uintptr_t)host;
    if (!h || h->scale120 == 0u) return 120u;
    return h->scale120;
}

int32_t ml_host_poll(uint64_t host, int32_t timeout_ms, MlEvent *out_buf, uint32_t cap) {
    MlHost *h = (MlHost *)(uintptr_t)host;
    if (!h) return 0;
    repeat_tick(h);
    if (h->q_count == 0u && !h->dead) {
        int32_t eff = timeout_ms;
        if (h->repeat_active && h->repeat_interval_ns > 0u) {
            uint64_t now = now_ns();
            int64_t rem_ns = h->repeat_next_ns > now ? (int64_t)(h->repeat_next_ns - now) : 0;
            int32_t rem_ms = (int32_t)((rem_ns + 999999) / 1000000);
            if (rem_ms < 0) rem_ms = 0;
            if (eff < 0 || rem_ms < eff) eff = rem_ms;
        }
        (void)pump_once(h, eff, 1);
        repeat_tick(h);
    }
    if (!out_buf || cap == 0u) return 0;
    uint32_t n = min_u32(h->q_count, cap);
    if (n > 0u) {
        memcpy(out_buf, h->q, (size_t)n * sizeof(MlEvent));
        if (n < h->q_count)
            memmove(h->q, h->q + n, (size_t)(h->q_count - n) * sizeof(MlEvent));
        h->q_count -= n;
    }
    return (int32_t)n;
}

/* Reset clip stack and paint the background on the active physical canvas. */
static void canvas_begin_frame(MlHost *h, uint32_t bg_argb) {
    if (!h || !h->pixels) return;
    h->clip_depth = 1;
    h->clip_overflow = 0u;
    h->clips[0].x = 0;
    h->clips[0].y = 0;
    h->clips[0].w = (int32_t)h->bw;
    h->clips[0].h = (int32_t)h->bh;
    size_t count = (size_t)h->bw * (size_t)h->bh;
    if ((bg_argb >> 24) == 255u) {
        uint32_t v = 0xFF000000u | (bg_argb & 0x00FFFFFFu);
        for (size_t i = 0; i < count; i++) h->pixels[i] = v;
    } else if ((bg_argb >> 24) == 0u) {
        memset(h->pixels, 0, count * sizeof(uint32_t));
    } else {
        uint32_t a = bg_argb >> 24;
        uint32_t v = (a << 24) | ((((bg_argb >> 16) & 255u) * a + 127u) / 255u << 16) |
                     ((((bg_argb >> 8) & 255u) * a + 127u) / 255u << 8) |
                     (((bg_argb & 255u) * a + 127u) / 255u);
        for (size_t i = 0; i < count; i++) h->pixels[i] = v;
    }
}

void ml_host_begin_frame(uint64_t host, uint32_t bg_argb) {
    MlHost *h = (MlHost *)(uintptr_t)host;
    if (!h) return;
    h->frame_active = 0;
    h->cur_buf = -1;
    h->pixels = NULL;
    int slot = acquire_frame_slot(h);
    if (slot < 0) {
        h->clip_depth = 1;
        h->clip_overflow = 0u;
        h->clips[0].x = 0;
        h->clips[0].y = 0;
        h->clips[0].w = 0;
        h->clips[0].h = 0;
        return;
    }
    ShmBuf *b = &h->bufs[slot];
    h->cur_buf = slot;
    h->frame_active = 1;
    h->pixels = (uint32_t *)b->map;
    h->bw = b->phys_w;
    h->bh = b->phys_h;
    canvas_begin_frame(h, bg_argb);
}

void ml_host_clip_push(uint64_t host, int32_t x, int32_t y, int32_t w, int32_t hgt) {
    MlHost *h = (MlHost *)(uintptr_t)host;
    if (!h) return;
    if (w < 0) { x += w; w = -w; }
    if (hgt < 0) { y += hgt; hgt = -hgt; }
    double s = (double)(h->scale120 ? h->scale120 : 120u) / 120.0;
    int32_t px = (int32_t)floor((double)x * s);
    int32_t py = (int32_t)floor((double)y * s);
    int32_t px2 = (int32_t)ceil((double)(x + w) * s);
    int32_t py2 = (int32_t)ceil((double)(y + hgt) * s);
    MlRect parent;
    if (h->clip_depth > 0) parent = h->clips[h->clip_depth - 1];
    else parent = (MlRect){ 0, 0, (int32_t)h->bw, (int32_t)h->bh };
    MlRect n;
    int32_t nx0 = px > parent.x ? px : parent.x;
    int32_t ny0 = py > parent.y ? py : parent.y;
    int32_t nx1 = px2 < parent.x + parent.w ? px2 : parent.x + parent.w;
    int32_t ny1 = py2 < parent.y + parent.h ? py2 : parent.y + parent.h;
    if (nx1 < nx0) nx1 = nx0;
    if (ny1 < ny0) ny1 = ny0;
    n.x = nx0;
    n.y = ny0;
    n.w = nx1 - nx0;
    n.h = ny1 - ny0;
    if (h->clip_depth <= 0) {
        h->clips[0] = n;
        h->clip_depth = 1;
        h->clip_overflow = 0u;
        return;
    }
    if (h->clip_depth >= ML_CLIP_DEPTH) {
        /* Overflow: ignore the push but remember it so pop stays balanced. */
        h->clip_overflow++;
        return;
    }
    h->clips[h->clip_depth++] = n;
}

void ml_host_clip_pop(uint64_t host) {
    MlHost *h = (MlHost *)(uintptr_t)host;
    if (!h) return;
    if (h->clip_overflow > 0u) {
        h->clip_overflow--;
        return;
    }
    if (h->clip_depth > 1) h->clip_depth--;
}

void ml_host_fill_rect(uint64_t host, int32_t x, int32_t y, int32_t w, int32_t hgt,
                       uint32_t fill_argb, uint32_t border_argb, int32_t border_w,
                       int32_t radius) {
    MlHost *h = (MlHost *)(uintptr_t)host;
    if (!h || !h->pixels) return;
    if (w < 0) { x += w; w = -w; }
    if (hgt < 0) { y += hgt; hgt = -hgt; }
    if (w <= 0 || hgt <= 0) return;
    double s = (double)(h->scale120 ? h->scale120 : 120u) / 120.0;
    double x0 = (double)x * s;
    double y0 = (double)y * s;
    double x1 = (double)(x + w) * s;
    double y1 = (double)(y + hgt) * s;
    double r = radius > 0 ? (double)radius * s : 0.0;
    double bw = border_w > 0 ? (double)border_w * s : 0.0;
    int has_border = border_w > 0 && border_argb != 0u && bw > 0.0;
    if (!has_border) {
        fill_rounded_sdf(h, x0, y0, x1, y1, r, fill_argb);
        return;
    }
    if (bw > (x1 - x0) * 0.5) bw = (x1 - x0) * 0.5;
    if (bw > (y1 - y0) * 0.5) bw = (y1 - y0) * 0.5;
    double ir = r > bw ? r - bw : 0.0;
    double ix0 = x0 + bw, iy0 = y0 + bw, ix1 = x1 - bw, iy1 = y1 - bw;
    if (ix1 <= ix0 || iy1 <= iy0) {
        fill_rounded_sdf(h, x0, y0, x1, y1, r, border_argb);
        return;
    }
    uint32_t fa = fill_argb >> 24;
    uint32_t ba = border_argb >> 24;
    MlRect clip = clip_current(h);
    if (clip.w <= 0 || clip.h <= 0) return;
    int32_t bx0 = (int32_t)floor(x0) - 1;
    int32_t by0 = (int32_t)floor(y0) - 1;
    int32_t bx1 = (int32_t)ceil(x1) + 1;
    int32_t by1 = (int32_t)ceil(y1) + 1;
    if (bx0 < clip.x) bx0 = clip.x;
    if (by0 < clip.y) by0 = clip.y;
    if (bx1 > clip.x + clip.w - 1) bx1 = clip.x + clip.w - 1;
    if (by1 > clip.y + clip.h - 1) by1 = clip.y + clip.h - 1;
    if (bx0 < 0) bx0 = 0;
    if (by0 < 0) by0 = 0;
    if (bx1 >= (int32_t)h->bw) bx1 = (int32_t)h->bw - 1;
    if (by1 >= (int32_t)h->bh) by1 = (int32_t)h->bh - 1;
    if (bx0 > bx1 || by0 > by1) return;
    uint32_t fr = (fill_argb >> 16) & 255u, fg = (fill_argb >> 8) & 255u, fb = fill_argb & 255u;
    uint32_t br = (border_argb >> 16) & 255u, bgc = (border_argb >> 8) & 255u, bb = border_argb & 255u;
    for (int32_t py = by0; py <= by1; py++) {
        uint32_t *row = h->pixels + (size_t)py * (size_t)h->bw;
        double cy = (double)py + 0.5;
        for (int32_t px = bx0; px <= bx1; px++) {
            double cx = (double)px + 0.5;
            double cov_o = rounded_rect_cov(cx, cy, x0, y0, x1, y1, r);
            if (cov_o <= 0.0) continue;
            double cov_i = rounded_rect_cov(cx, cy, ix0, iy0, ix1, iy1, ir);
            if (cov_i > cov_o) cov_i = cov_o;
            uint32_t dst = row[px];
            if (cov_i > 0.0 && fa > 0u) {
                uint32_t a = (uint32_t)lround(cov_i * (double)fa);
                if (a >= 255u && fa >= 255u) dst = 0xFF000000u | (fr << 16) | (fg << 8) | fb;
                else if (a > 0u) dst = blend_pixel(dst, fr, fg, fb, a);
            }
            double cov_b = cov_o - cov_i;
            if (cov_b > 0.0 && ba > 0u) {
                uint32_t a = (uint32_t)lround(cov_b * (double)ba);
                if (a >= 255u && ba >= 255u) dst = 0xFF000000u | (br << 16) | (bgc << 8) | bb;
                else if (a > 0u) dst = blend_pixel(dst, br, bgc, bb, a);
            }
            row[px] = dst;
        }
    }
}

void ml_host_draw_line(uint64_t host, float x0, float y0, float x1, float y1,
                       float thickness, uint32_t argb) {
    MlHost *h = (MlHost *)(uintptr_t)host;
    if (!h || !h->pixels) return;
    double s = (double)(h->scale120 ? h->scale120 : 120u) / 120.0;
    double r = (double)thickness * s * 0.5;
    if (r < 0.25) r = 0.25;
    draw_line_phys(h, (double)x0 * s, (double)y0 * s, (double)x1 * s, (double)y1 * s,
                   r, argb);
}

static void icon_stroke(MlHost *h, double ox, double oy, double unit,
                        const double *pts, int count, double stroke_vb, uint32_t argb) {
    double radius = 0.5 * stroke_vb * unit;
    for (int i = 0; i + 1 < count; i++) {
        double ax = ox + pts[i * 2] * unit;
        double ay = oy + pts[i * 2 + 1] * unit;
        double bx = ox + pts[i * 2 + 2] * unit;
        double by = oy + pts[i * 2 + 3] * unit;
        draw_line_phys(h, ax, ay, bx, by, radius, argb);
    }
}

void ml_host_draw_icon(uint64_t host, uint32_t icon_id, int32_t x, int32_t y,
                       int32_t size, uint32_t argb) {
    MlHost *h = (MlHost *)(uintptr_t)host;
    if (!h || !h->pixels || icon_id == 0u || icon_id > 10u || size <= 0) return;
    double s = (double)(h->scale120 ? h->scale120 : 120u) / 120.0;
    double ox = (double)x * s;
    double oy = (double)y * s;
    double sz = (double)size * s;
    double unit = sz / 16.0;
    if (unit <= 0.0) return;
    switch (icon_id) {
        case 1u: { /* Plus */
            static const double p1[] = { 8, 3.25, 8, 12.75 };
            static const double p2[] = { 3.25, 8, 12.75, 8 };
            icon_stroke(h, ox, oy, unit, p1, 2, 1.5, argb);
            icon_stroke(h, ox, oy, unit, p2, 2, 1.5, argb);
            break;
        }
        case 2u: { /* Close */
            static const double p1[] = { 4, 4, 12, 12 };
            static const double p2[] = { 12, 4, 4, 12 };
            icon_stroke(h, ox, oy, unit, p1, 2, 1.5, argb);
            icon_stroke(h, ox, oy, unit, p2, 2, 1.5, argb);
            break;
        }
        case 3u: { /* SidebarLeft */
            static const double p1[] = { 2.5, 2.5, 2.5, 13.5 };
            static const double p2[] = { 12, 3.5, 7.5, 8, 12, 12.5 };
            icon_stroke(h, ox, oy, unit, p1, 2, 1.5, argb);
            icon_stroke(h, ox, oy, unit, p2, 3, 1.5, argb);
            break;
        }
        case 4u: { /* SidebarRight */
            static const double p1[] = { 2.5, 2.5, 2.5, 13.5 };
            static const double p2[] = { 7.5, 3.5, 12, 8, 7.5, 12.5 };
            icon_stroke(h, ox, oy, unit, p1, 2, 1.5, argb);
            icon_stroke(h, ox, oy, unit, p2, 3, 1.5, argb);
            break;
        }
        case 5u: { /* Pencil */
            static const double p1[] = { 3, 13, 3.9, 9.7, 10.8, 2.8, 13.2, 5.2,
                                         6.3, 12.1, 3, 13 };
            static const double p2[] = { 9.5, 4.1, 11.9, 6.5 };
            icon_stroke(h, ox, oy, unit, p1, 6, 1.5, argb);
            icon_stroke(h, ox, oy, unit, p2, 2, 1.5, argb);
            break;
        }
        case 6u: { /* Archive */
            static const double p1[] = { 3, 9.5, 3, 12.75, 13, 12.75, 13, 9.5 };
            static const double p2[] = { 8, 2.75, 8, 9.75 };
            static const double p3[] = { 5.25, 7, 8, 9.75, 10.75, 7 };
            icon_stroke(h, ox, oy, unit, p1, 4, 1.5, argb);
            icon_stroke(h, ox, oy, unit, p2, 2, 1.5, argb);
            icon_stroke(h, ox, oy, unit, p3, 3, 1.5, argb);
            break;
        }
        case 7u: { /* Restore */
            static const double p1[] = { 3, 9.5, 3, 12.75, 13, 12.75, 13, 9.5 };
            static const double p2[] = { 8, 9.75, 8, 2.75 };
            static const double p3[] = { 5.25, 5.5, 8, 2.75, 10.75, 5.5 };
            icon_stroke(h, ox, oy, unit, p1, 4, 1.5, argb);
            icon_stroke(h, ox, oy, unit, p2, 2, 1.5, argb);
            icon_stroke(h, ox, oy, unit, p3, 3, 1.5, argb);
            break;
        }
        case 8u: { /* Settings (sliders) */
            static const double l1[] = { 2.5, 4.5, 13.5, 4.5 };
            static const double l2[] = { 2.5, 8.0, 13.5, 8.0 };
            static const double l3[] = { 2.5, 11.5, 13.5, 11.5 };
            icon_stroke(h, ox, oy, unit, l1, 2, 1.5, argb);
            icon_stroke(h, ox, oy, unit, l2, 2, 1.5, argb);
            icon_stroke(h, ox, oy, unit, l3, 2, 1.5, argb);
            fill_circle_sdf(h, ox + 5.5 * unit, oy + 4.5 * unit, 1.6 * unit, argb);
            fill_circle_sdf(h, ox + 10.5 * unit, oy + 8.0 * unit, 1.6 * unit, argb);
            fill_circle_sdf(h, ox + 6.5 * unit, oy + 11.5 * unit, 1.6 * unit, argb);
            break;
        }
        case 9u: { /* Check */
            static const double p[] = { 3.2, 8.4, 6.6, 11.6, 12.8, 4.6 };
            icon_stroke(h, ox, oy, unit, p, 3, 2.0, argb);
            break;
        }
        case 10u: { /* Bullet */
            fill_circle_sdf(h, ox + 8.0 * unit, oy + 8.0 * unit, 0.22 * sz, argb);
            break;
        }
        default:
            break;
    }
}

int32_t ml_host_measure_text(uint64_t host, const uint8_t *utf8, uint64_t len,
                             float size_px, uint32_t face) {
    MlHost *h = (MlHost *)(uintptr_t)host;
    if (!utf8 || len == 0u) return 0;
    uint32_t scale120 = h && h->scale120 ? h->scale120 : 120u;
    uint32_t size_q = quad_size_for(size_px, scale120);
    if (face >= ML_FACE_COUNT) face = 0u;
    int use_ft = h && ensure_fonts(h);
    int64_t pen = text_advance_fx(h, utf8, len, size_q, (uint8_t)face, use_ft);
    return fx_to_logical(pen, scale120);
}

int32_t ml_host_hit_char(uint64_t host, const uint8_t *utf8, uint64_t len,
                         float size_px, uint32_t face, int32_t target_x) {
    MlHost *h = (MlHost *)(uintptr_t)host;
    if (!utf8 || len == 0u) return 0;
    uint32_t scale120 = h && h->scale120 ? h->scale120 : 120u;
    uint32_t size_q = quad_size_for(size_px, scale120);
    if (face >= ML_FACE_COUNT) face = 0u;
    int use_ft = h && ensure_fonts(h);

    int64_t pen = 0;
    int32_t best_off = 0;
    double best_dist = fabs((double)target_x);
    uint64_t pos = 0;
    const MlGlyph *prev = NULL;
    uint32_t fb_adv_fx = (uint32_t)fallback_advance_q(size_q) * 64u;
    while (pos < len) {
        uint32_t cp = utf8_next_decoded(utf8, len, &pos);
        if (cp == 0u) break;
        if (cp == '\n' || cp == '\r') {
            prev = NULL;
        } else {
            const MlGlyph *g = use_ft ? glyph_get(h, cp, size_q, (uint8_t)face) : NULL;
            if (g) {
                pen += text_kern_fx(h, prev, g);
                pen += g->advance_fx;
                prev = g;
            } else {
                pen += (int64_t)fb_adv_fx;
                prev = NULL;
            }
        }
        double x = ((double)pen / 64.0) * 120.0 / (double)scale120;
        double d = fabs(x - (double)target_x);
        if (d < best_dist) {
            best_dist = d;
            best_off = (int32_t)pos;
        }
    }
    return best_off;
}

/* Physical cap height in pixels for the requested size/face. */
static int32_t face_cap_height_px(MlHost *h, uint32_t size_q, uint8_t face, int use_ft) {
    double em_px = (double)size_q / 64.0;
    if (use_ft && h) {
        const MlGlyph *g = glyph_get(h, 'H', size_q, face);
        if (!g) g = glyph_get(h, 'A', size_q, face);
        if (g) {
            double top = (double)g->top;
            if (top >= em_px * 0.45 && top <= em_px * 0.95)
                return (int32_t)lround(top);
        }
    }
    int32_t fb = (int32_t)lround(em_px * 0.71);
    if (fb < 1) fb = 1;
    return fb;
}

int32_t ml_host_draw_text(uint64_t host, int32_t x, int32_t y, const uint8_t *utf8,
                          uint64_t len, float size_px, uint32_t face, uint32_t fg_argb) {
    MlHost *h = (MlHost *)(uintptr_t)host;
    if (!utf8 || len == 0u) return 0;
    uint32_t scale120 = h && h->scale120 ? h->scale120 : 120u;
    double s = (double)scale120 / 120.0;
    uint32_t size_q = quad_size_for(size_px, scale120);
    if (face >= ML_FACE_COUNT) face = 0u;
    int use_ft = h ? ensure_fonts(h) : 0;
    if (!h || !h->pixels) {
        int64_t pen = text_advance_fx(h, utf8, len, size_q, (uint8_t)face, use_ft);
        return fx_to_logical(pen, scale120);
    }

    double em_px = (double)size_q / 64.0;
    int32_t cap_px = face_cap_height_px(h, size_q, (uint8_t)face, use_ft);
    double baseline_f = (double)y * s + 0.5 * (em_px + (double)cap_px);
    int32_t baseline = (int32_t)lround(baseline_f);
    int64_t pen_fx = (int64_t)lround((double)x * s * 64.0);
    uint32_t sa = fg_argb >> 24;
    uint32_t sr = (fg_argb >> 16) & 255u;
    uint32_t sg = (fg_argb >> 8) & 255u;
    uint32_t sb = fg_argb & 255u;
    MlRect clip = clip_current(h);
    const MlGlyph *prev = NULL;

    uint64_t pos = 0;
    while (pos < len) {
        uint32_t cp = utf8_next_decoded(utf8, len, &pos);
        if (cp == 0u) break;
        if (cp == '\n' || cp == '\r') {
            prev = NULL;
            continue;
        }
        const MlGlyph *g = use_ft ? glyph_get(h, cp, size_q, (uint8_t)face) : NULL;
        if (!g) {
            int32_t pf = (int32_t)pen_fx;
            draw_fallback_glyph(h, cp, &pf, baseline, size_q, fg_argb);
            pen_fx = pf;
            prev = NULL;
            continue;
        }
        int32_t kern = text_kern_fx(h, prev, g);
        pen_fx += kern;
        prev = g;
        if (g->len > 0u && g->w > 0 && g->h > 0 && sa != 0u) {
            int32_t gx = (int32_t)((pen_fx + 32) >> 6) + g->left;
            int32_t gy = baseline - g->top;
            if (clip.w > 0 && clip.h > 0) {
                const uint8_t *bm = h->arena + g->off;
                for (int32_t gy_row = 0; gy_row < g->h; gy_row++) {
                    int32_t py = gy + gy_row;
                    if (py < clip.y || py >= clip.y + clip.h) continue;
                    if (py < 0 || py >= (int32_t)h->bh) continue;
                    uint32_t *row = h->pixels + (size_t)py * (size_t)h->bw;
                    const uint8_t *src = bm + (size_t)gy_row * (size_t)g->w;
                    for (int32_t gx_col = 0; gx_col < g->w; gx_col++) {
                        uint32_t cov = src[gx_col];
                        if (cov == 0u) continue;
                        int32_t px = gx + gx_col;
                        if (px < clip.x || px >= clip.x + clip.w) continue;
                        if (px < 0 || px >= (int32_t)h->bw) continue;
                        uint32_t a = (cov * sa + 127u) / 255u;
                        if (a == 0u) continue;
                        row[px] = blend_pixel(row[px], sr, sg, sb, a);
                    }
                }
            }
        }
        pen_fx += g->advance_fx;
    }
    int64_t end_px = pen_fx - (int64_t)lround((double)x * s * 64.0);
    return fx_to_logical(end_px, scale120);
}

void ml_host_set_cursor(uint64_t host, uint32_t shape) {
    MlHost *h = (MlHost *)(uintptr_t)host;
    if (!h) return;
    if (shape > 2u) shape = 0u;
    if (h->cursor_shape == shape) return;
    h->cursor_shape = shape;
    if (h->ptr_valid) cursor_apply(h);
}

void ml_host_clipboard_set(uint64_t host, const uint8_t *utf8, uint64_t len) {
    MlHost *h = (MlHost *)(uintptr_t)host;
    if (!h) return;
    size_t n = (size_t)len;
    uint8_t *copy = NULL;
    if (utf8 && n > 0u) {
        copy = (uint8_t *)malloc(n);
        if (!copy) return;
        memcpy(copy, utf8, n);
    }
    free(h->clip_data);
    h->clip_data = copy;
    h->clip_len = copy ? n : 0u;

    if (!h->dpy || h->dead || !h->data_mgr || !h->if_data_source) return;
    data_device_ensure(h);
    if (!h->data_dev) return;
    if (h->data_source) {
        proxy_destroy_req(h, (struct wl_proxy *)h->data_source, DATA_SOURCE_DESTROY);
        h->data_source = NULL;
    }
    uint32_t ver = h->wl.proxy_get_version((struct wl_proxy *)h->data_mgr);
    struct wl_data_source *src = (struct wl_data_source *)h->wl.proxy_marshal_flags(
        (struct wl_proxy *)h->data_mgr, DATA_MGR_CREATE_SOURCE, h->if_data_source,
        ver, 0u, NULL);
    if (!src) return;
    if (h->wl.proxy_add_listener((struct wl_proxy *)src, &k_source_listener, h) < 0) {
        proxy_destroy_req(h, (struct wl_proxy *)src, DATA_SOURCE_DESTROY);
        return;
    }
    uint32_t sver = h->wl.proxy_get_version((struct wl_proxy *)src);
    (void)h->wl.proxy_marshal_flags((struct wl_proxy *)src, DATA_SOURCE_OFFER, NULL,
                                    sver, 0u, "text/plain;charset=utf-8");
    (void)h->wl.proxy_marshal_flags((struct wl_proxy *)src, DATA_SOURCE_OFFER, NULL,
                                    sver, 0u, "text/plain");
    (void)h->wl.proxy_marshal_flags((struct wl_proxy *)src, DATA_SOURCE_OFFER, NULL,
                                    sver, 0u, "UTF8_STRING");
    h->data_source = src;
    uint32_t dver = h->wl.proxy_get_version((struct wl_proxy *)h->data_dev);
    (void)h->wl.proxy_marshal_flags((struct wl_proxy *)h->data_dev,
                                    DATA_DEVICE_SET_SELECTION, NULL, dver, 0u,
                                    src, h->input_serial);
    (void)flush_or_wait(h, 0);
}

int32_t ml_host_clipboard_get(uint64_t host, uint8_t *out_buf, uint32_t cap) {
    MlHost *h = (MlHost *)(uintptr_t)host;
    if (!h || !out_buf || cap == 0u || !h->dpy || h->dead || !h->sel_offer) return 0;
    int fds[2];
    if (pipe(fds) != 0) return 0;
    int fl = fcntl(fds[0], F_GETFL, 0);
    if (fl >= 0) (void)fcntl(fds[0], F_SETFL, fl | O_NONBLOCK);
    uint32_t over = h->wl.proxy_get_version((struct wl_proxy *)h->sel_offer);
    (void)h->wl.proxy_marshal_flags((struct wl_proxy *)h->sel_offer, DATA_OFFER_RECEIVE,
                                    NULL, over, 0u, "text/plain;charset=utf-8", fds[1]);
    (void)flush_or_wait(h, 10);
    close(fds[1]);

    uint32_t total = 0u;
    uint64_t deadline = now_ns() + 150000000ull;
    while (total < cap) {
        uint64_t now = now_ns();
        if (now >= deadline) break;
        int rem_ms = (int)((deadline - now + 999999ull) / 1000000ull);
        if (rem_ms < 0) rem_ms = 0;
        struct pollfd pfd;
        pfd.fd = fds[0];
        pfd.events = POLLIN;
        pfd.revents = 0;
        int r = poll(&pfd, 1, rem_ms > 25 ? 25 : rem_ms);
        if (r <= 0) {
            if (r == 0) continue;
            break;
        }
        if (pfd.revents & POLLIN) {
            for (;;) {
                ssize_t n = read(fds[0], out_buf + total, (size_t)(cap - total));
                if (n > 0) {
                    total += (uint32_t)n;
                    if (total >= cap) break;
                    continue;
                }
                if (n == 0) {
                    close(fds[0]);
                    return (int32_t)total;
                }
                if (n < 0 && errno == EINTR) continue;
                if (n < 0 && errno == EAGAIN) break;
                close(fds[0]);
                return (int32_t)total;
            }
        } else if (pfd.revents & (POLLERR | POLLHUP | POLLNVAL)) {
            break;
        }
    }
    close(fds[0]);
    return (int32_t)total;
}

int32_t ml_host_present(uint64_t host) {
    MlHost *h = (MlHost *)(uintptr_t)host;
    if (!h || h->dead || !h->dpy || !h->surface) return 0;
    if (!h->frame_active || h->cur_buf < 0 || h->cur_buf >= ML_BUF_SLOTS) return 0;
    ShmBuf *b = &h->bufs[h->cur_buf];
    if (!b->buffer || !b->map) return 0;
    uint32_t sver = h->wl.proxy_get_version((struct wl_proxy *)h->surface);

    (void)h->wl.proxy_marshal_flags((struct wl_proxy *)h->surface, WL_SURFACE_ATTACH, NULL,
                                    sver, 0u, b->buffer, 0, 0);
    if (h->viewport) {
        uint32_t vver = h->wl.proxy_get_version((struct wl_proxy *)h->viewport);
        (void)h->wl.proxy_marshal_flags((struct wl_proxy *)h->viewport,
                                        VIEWPORT_SET_DESTINATION, NULL, vver, 0u,
                                        (int32_t)h->w, (int32_t)h->h);
    } else if (h->scale120 % 120u == 0u) {
        int32_t iscale = (int32_t)(h->scale120 / 120u);
        if (sver >= 3u) {
            (void)h->wl.proxy_marshal_flags((struct wl_proxy *)h->surface,
                                            WL_SURFACE_SET_BUFFER_SCALE, NULL, sver, 0u,
                                            iscale);
        }
    }
    if (sver >= 4u) {
        (void)h->wl.proxy_marshal_flags((struct wl_proxy *)h->surface, WL_SURFACE_DAMAGE_BUFFER,
                                        NULL, sver, 0u, 0, 0, (int32_t)b->phys_w,
                                        (int32_t)b->phys_h);
    } else {
        (void)h->wl.proxy_marshal_flags((struct wl_proxy *)h->surface, WL_SURFACE_DAMAGE,
                                        NULL, sver, 0u, 0, 0, (int32_t)h->w, (int32_t)h->h);
    }
    (void)h->wl.proxy_marshal_flags((struct wl_proxy *)h->surface, WL_SURFACE_COMMIT, NULL,
                                    sver, 0u);
    b->busy = 1;
    h->cur_buf = -1;
    h->frame_active = 0;
    h->pixels = NULL;
    (void)flush_or_wait(h, 0);
    return 1;
}

/* -------------------------------------------------------------------------- */
/* Internal test harness hooks (only with -DSHM_TEST_INTERNAL)                */
/* -------------------------------------------------------------------------- */

#ifdef SHM_TEST_INTERNAL
MlHost *ml_test_host_new(uint32_t logical_w, uint32_t logical_h, uint32_t scale120) {
    MlHost *h = (MlHost *)calloc(1, sizeof(MlHost));
    if (!h) return NULL;
    h->w = logical_w;
    h->h = logical_h;
    h->scale120 = scale120 ? scale120 : 120u;
    compute_phys(h, &h->phys_w, &h->phys_h);
    h->bw = h->phys_w;
    h->bh = h->phys_h;
    h->pixels = (uint32_t *)calloc((size_t)h->bw * (size_t)h->bh, sizeof(uint32_t));
    if (!h->pixels) {
        free(h);
        return NULL;
    }
    h->clip_depth = 1;
    h->clips[0] = (MlRect){ 0, 0, (int32_t)h->bw, (int32_t)h->bh };
    h->frame_active = 1;
    h->cur_buf = -1;
    return h;
}

void ml_test_host_free(MlHost *h) {
    if (!h) return;
    free(h->pixels);
    h->pixels = NULL;
    host_cleanup(h);
}

void ml_test_begin_frame(MlHost *h, uint32_t bg_argb) {
    if (!h) return;
    canvas_begin_frame(h, bg_argb);
}

uint32_t *ml_test_pixels(MlHost *h) {
    return h ? h->pixels : NULL;
}

void ml_test_free_canvas(MlHost *h) {
    if (!h) return;
    free(h->pixels);
    h->pixels = NULL;
}

uint32_t ml_test_utf8_next(const uint8_t *s, uint64_t len, uint64_t *pos) {
    return utf8_next_decoded(s, len, pos);
}

uint32_t ml_test_blend(uint32_t dst, uint32_t srgb_r, uint32_t g, uint32_t b, uint32_t a) {
    ensure_gamma_lut();
    return blend_pixel(dst, srgb_r, g, b, a);
}

void ml_test_legacy_cleanup(MlHost *h) {
    if (!h) return;
    host_cleanup(h);
}
#endif
