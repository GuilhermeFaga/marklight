/*
 * Ultra-low-RAM native Linux Wayland host for Marklight.
 *
 * Wayland (wl_shm + xdg-shell), xkbcommon and FreeType2 are all loaded at
 * runtime with dlopen(), so this translation unit compiles with no -dev
 * headers and links only against libc / libm / libdl.
 */
#include "wl_shm_host.h"

#include <dlfcn.h>
#include <errno.h>
#include <linux/input-event-codes.h>
#include <math.h>
#include <poll.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/syscall.h>
#include <unistd.h>

/* Provided by glibc/musl in default-source mode; declared here so strict
   -std=c23 builds need no feature-test macros. */
extern long syscall(long number, ...);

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
struct xdg_positioner;
struct xdg_popup;
struct zxdg_decoration_manager_v1;
struct zxdg_toplevel_decoration_v1;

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

/* Protocol interface tables needed to send xdg-shell and decoration requests. */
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

#define WL_MARSHAL_FLAG_DESTROY 1u

#define WL_DISPLAY_GET_REGISTRY 1u
#define WL_REGISTRY_BIND        0u
#define WL_COMPOSITOR_CREATE_SURFACE 0u
#define WL_SURFACE_DESTROY     0u
#define WL_SURFACE_ATTACH      1u
#define WL_SURFACE_DAMAGE      2u
#define WL_SURFACE_COMMIT      6u
#define WL_SHM_CREATE_POOL     0u
#define WL_SHM_POOL_CREATE_BUFFER 0u
#define WL_SHM_POOL_DESTROY    1u
#define WL_BUFFER_DESTROY      0u
#define WL_SEAT_GET_POINTER    0u
#define WL_SEAT_GET_KEYBOARD   1u
#define WL_SEAT_RELEASE        3u
#define WL_POINTER_RELEASE     1u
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
                             uint32_t locked, uint32_t layout_0, uint32_t layout_1,
                             uint32_t layout_2, uint32_t layout_3, uint32_t group);
    uint32_t (*state_key_get_one_sym)(struct xkb_state *state, uint32_t keycode);
    uint32_t (*state_key_get_utf32)(struct xkb_state *state, uint32_t keycode);
    int (*state_mod_name_is_active)(struct xkb_state *state, const char *name, int type);
    uint32_t (*keysym_to_utf32)(uint32_t keysym);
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
} FtApi;

/* -------------------------------------------------------------------------- */
/* Font / glyph cache state                                                   */
/* -------------------------------------------------------------------------- */

#define ML_EVENT_CAP    256u
#define ML_CLIP_DEPTH   16
#define ML_GLYPH_CAP    512u
#define ML_GLYPH_ARENA  (256u * 1024u)
#define ML_FACE_COUNT   4u
#define ML_MAX_DIM      8192u

typedef struct MlRect {
    int32_t x, y, w, h;
} MlRect;

typedef struct MlGlyph {
    uint32_t cp;
    uint32_t size_q;
    uint32_t off;
    int32_t  advance_fx;
    int16_t  w, h;
    int16_t  left, top;
    uint16_t len;
    uint8_t  face;
    uint8_t  valid;
} MlGlyph;

typedef struct MlRetiredBuf {
    struct wl_buffer *buffer;
    void *map;
    size_t size;
    int used;
} MlRetiredBuf;

/* Prefix of FT_FaceRec / FT_GlyphSlotRec (LP64 ABI layout matches FreeType 2). */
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
} MlFTFacePrefix;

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

    void *xkb_lib;
    XkbApi xkb;
    struct xkb_context *xkb_ctx;
    struct xkb_keymap *xkb_map;
    struct xkb_state *xkb_state;

    void *ft_lib;
    FtApi ft;
    void *ft_library;
    void *faces[ML_FACE_COUNT];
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

    /* The single live wl_shm buffer. */
    struct wl_buffer *buffer;
    void *map;
    size_t map_size;
    uint32_t *pixels;
    uint32_t bw, bh;
    int busy;
    MlRetiredBuf retired[4];

    uint32_t w, h;
    int configured;
    int ready;
    int dead;
    char title[256];

    /* Pointer / keyboard state. */
    int32_t ptr_x, ptr_y;
    int has_focus;

    /* Event queue. */
    MlEvent q[ML_EVENT_CAP];
    uint32_t q_count;

    /* Clip stack. */
    MlRect clips[ML_CLIP_DEPTH];
    int clip_depth;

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

static void push_event(MlHost *h, uint32_t kind, uint32_t mods, int32_t a, int32_t b) {
    if (!h || h->q_count >= ML_EVENT_CAP) return;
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

static void wait_release(MlHost *h, int max_ms) {
    if (!h || !h->busy) return;
    int budget = max_ms > 0 ? max_ms : 0;
    while (h->busy && budget > 0 && !h->dead) {
        int slice = budget < 5 ? budget : 5;
        (void)pump_once(h, slice, 0);
        budget -= slice;
    }
}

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

/* Forward declaration: buffer listener is defined after callbacks. */
static const struct wl_buffer_listener k_buffer_listener;

static int ensure_buffer(MlHost *h) {
    if (!h || !h->shm || h->w == 0u || h->h == 0u) return 0;
    if (h->buffer && h->bw == h->w && h->bh == h->h && h->pixels) return 1;
    if (h->busy) wait_release(h, 100);

    struct wl_buffer *nb = NULL;
    void *nmap = NULL;
    size_t nsize = 0;
    if (!create_buffer_resources(h, h->w, h->h, &nb, &nmap, &nsize)) return 0;
    if (h->wl.proxy_add_listener((struct wl_proxy *)nb, &k_buffer_listener, h) < 0) {
        proxy_destroy_req(h, (struct wl_proxy *)nb, WL_BUFFER_DESTROY);
        munmap(nmap, nsize);
        return 0;
    }

    if (h->buffer) {
        if (!h->busy) {
            /* Compositor already released (or never took) this buffer. */
            proxy_destroy_req(h, (struct wl_proxy *)h->buffer, WL_BUFFER_DESTROY);
            if (h->map) munmap(h->map, h->map_size);
        } else {
            int slot = -1;
            for (int i = 0; i < 4; i++) {
                if (!h->retired[i].used) {
                    slot = i;
                    break;
                }
            }
            if (slot < 0) {
                wait_release(h, 100);
                for (int i = 0; i < 4; i++) {
                    if (!h->retired[i].used) {
                        slot = i;
                        break;
                    }
                }
            }
            if (slot < 0) {
                /* Last resort after waiting: drop the oldest retired buffer. */
                slot = 0;
                if (h->retired[0].buffer)
                    proxy_destroy_req(h, (struct wl_proxy *)h->retired[0].buffer, WL_BUFFER_DESTROY);
                if (h->retired[0].map) munmap(h->retired[0].map, h->retired[0].size);
                h->retired[0].used = 0;
            }
            h->retired[slot].buffer = h->buffer;
            h->retired[slot].map = h->map;
            h->retired[slot].size = h->map_size;
            h->retired[slot].used = 1;
        }
        h->buffer = NULL;
        h->map = NULL;
        h->map_size = 0;
        h->pixels = NULL;
        h->busy = 0;
    }

    h->buffer = nb;
    h->map = nmap;
    h->map_size = nsize;
    h->pixels = (uint32_t *)nmap;
    h->bw = h->w;
    h->bh = h->h;
    h->busy = 0;
    return 1;
}

/* -------------------------------------------------------------------------- */
/* Wayland callbacks                                                          */
/* -------------------------------------------------------------------------- */

static void buffer_release(void *data, struct wl_buffer *buffer) {
    MlHost *h = (MlHost *)data;
    if (!h || !buffer) return;
    if (buffer == h->buffer) {
        h->busy = 0;
        return;
    }
    for (int i = 0; i < 4; i++) {
        if (h->retired[i].used && h->retired[i].buffer == buffer) {
            if (h->retired[i].buffer)
                proxy_destroy_req(h, (struct wl_proxy *)h->retired[i].buffer, WL_BUFFER_DESTROY);
            if (h->retired[i].map) munmap(h->retired[i].map, h->retired[i].size);
            h->retired[i].used = 0;
            h->retired[i].buffer = NULL;
            h->retired[i].map = NULL;
            h->retired[i].size = 0;
            return;
        }
    }
}

static const struct wl_buffer_listener k_buffer_listener = {
    .release = buffer_release,
};

static void shm_format(void *data, struct wl_shm *shm, uint32_t format) {
    (void)data;
    (void)shm;
    (void)format;
}

static const struct wl_shm_listener k_shm_listener = {
    .format = shm_format,
};

static void surface_enter(void *data, struct wl_surface *surface, struct wl_output *output) {
    (void)data;
    (void)surface;
    (void)output;
}

static void surface_leave(void *data, struct wl_surface *surface, struct wl_output *output) {
    (void)data;
    (void)surface;
    (void)output;
}

static const struct wl_surface_listener k_surface_listener = {
    .enter = surface_enter,
    .leave = surface_leave,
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
    if (!h || width <= 0 || height <= 0) return;
    uint32_t nw = clamp_dim((uint32_t)width, h->w);
    uint32_t nh = clamp_dim((uint32_t)height, h->h);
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
    (void)data;
    (void)toplevel;
    (void)width;
    (void)height;
}

static void toplevel_wm_capabilities(void *data, struct xdg_toplevel *toplevel,
                                     struct wl_array *capabilities) {
    (void)data;
    (void)toplevel;
    (void)capabilities;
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
    (void)data;
    (void)decoration;
    (void)mode;
}

static const struct zxdg_toplevel_decoration_v1_listener k_deco_listener = {
    .configure = deco_configure,
};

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

static void ptr_enter(void *data, struct wl_pointer *pointer, uint32_t serial,
                      struct wl_surface *surface, int32_t sx, int32_t sy) {
    (void)pointer;
    (void)serial;
    (void)surface;
    MlHost *h = (MlHost *)data;
    if (!h) return;
    h->ptr_x = (int32_t)(sx / 256);
    h->ptr_y = (int32_t)(sy / 256);
    push_event(h, 5u, current_mods(h), h->ptr_x, h->ptr_y);
}

static void ptr_leave(void *data, struct wl_pointer *pointer, uint32_t serial,
                      struct wl_surface *surface) {
    (void)data;
    (void)pointer;
    (void)serial;
    (void)surface;
}

static void ptr_motion(void *data, struct wl_pointer *pointer, uint32_t time_ms,
                       int32_t sx, int32_t sy) {
    (void)pointer;
    (void)time_ms;
    MlHost *h = (MlHost *)data;
    if (!h) return;
    h->ptr_x = (int32_t)(sx / 256);
    h->ptr_y = (int32_t)(sy / 256);
    push_event(h, 5u, current_mods(h), h->ptr_x, h->ptr_y);
}

static void ptr_button(void *data, struct wl_pointer *pointer, uint32_t serial,
                       uint32_t time_ms, uint32_t button, uint32_t state) {
    (void)pointer;
    (void)serial;
    (void)time_ms;
    MlHost *h = (MlHost *)data;
    if (!h) return;
    uint32_t btn = 0u;
    if (button == BTN_LEFT) btn = 1u;
    else if (button == BTN_MIDDLE) btn = 2u;
    else if (button == BTN_RIGHT) btn = 3u;
    if (btn == 0u) return;
    uint32_t mods = current_mods(h) | (btn << 8);
    uint32_t kind = state == 1u ? 3u : 4u;
    push_event(h, kind, mods, h->ptr_x, h->ptr_y);
}

static void ptr_axis(void *data, struct wl_pointer *pointer, uint32_t time_ms,
                     uint32_t axis, int32_t value) {
    (void)pointer;
    (void)time_ms;
    MlHost *h = (MlHost *)data;
    if (!h) return;
    double v = (double)value / 256.0;
    double scaled = v * 2.4;
    if (scaled > 32767.0) scaled = 32767.0;
    if (scaled < -32767.0) scaled = -32767.0;
    int32_t delta = (int32_t)llround(scaled);
    if (axis == WL_POINTER_AXIS_VERTICAL_SCROLL) push_event(h, 6u, current_mods(h), 0, delta);
    else if (axis == WL_POINTER_AXIS_HORIZONTAL_SCROLL) push_event(h, 6u, current_mods(h), delta, 0);
}

static void ptr_frame(void *data, struct wl_pointer *pointer) {
    (void)data;
    (void)pointer;
}

static void ptr_axis_source(void *data, struct wl_pointer *pointer, uint32_t source) {
    (void)data;
    (void)pointer;
    (void)source;
}

static void ptr_axis_stop(void *data, struct wl_pointer *pointer, uint32_t time_ms, uint32_t axis) {
    (void)data;
    (void)pointer;
    (void)time_ms;
    (void)axis;
}

static void ptr_axis_discrete(void *data, struct wl_pointer *pointer, uint32_t axis, int32_t discrete) {
    (void)data;
    (void)pointer;
    (void)axis;
    (void)discrete;
}

static void ptr_axis_value120(void *data, struct wl_pointer *pointer, uint32_t axis, int32_t value120) {
    (void)data;
    (void)pointer;
    (void)axis;
    (void)value120;
}

static void ptr_axis_relative(void *data, struct wl_pointer *pointer, uint32_t axis, uint32_t direction) {
    (void)data;
    (void)pointer;
    (void)axis;
    (void)direction;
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
    (void)keyboard;
    (void)serial;
    (void)surface;
    (void)keys;
    MlHost *h = (MlHost *)data;
    if (h) h->has_focus = 1;
}

static void kbd_leave(void *data, struct wl_keyboard *keyboard, uint32_t serial,
                      struct wl_surface *surface) {
    (void)keyboard;
    (void)serial;
    (void)surface;
    MlHost *h = (MlHost *)data;
    if (!h) return;
    h->has_focus = 0;
    if (h->xkb_state)
        (void)h->xkb.state_update_mask(h->xkb_state, 0, 0, 0, 0, 0, 0, 0, 0);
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
        default: return 0;
    }
}

static void kbd_key(void *data, struct wl_keyboard *keyboard, uint32_t serial,
                    uint32_t time_ms, uint32_t key, uint32_t state) {
    (void)keyboard;
    (void)serial;
    (void)time_ms;
    MlHost *h = (MlHost *)data;
    if (!h || !h->xkb_state || state != 1u) return;
    uint32_t kc = key + 8u;
    uint32_t sym = h->xkb.state_key_get_one_sym(h->xkb_state, kc);
    uint32_t mods = current_mods(h);
    int32_t named = named_key_code(sym);
    if (named != 0) {
        push_event(h, 7u, mods, named, 0);
        return;
    }
    if ((mods & (2u | 4u | 8u)) != 0u) {
        uint32_t ch = h->xkb.keysym_to_utf32(sym);
        if (ch >= 'A' && ch <= 'Z') ch += 32u;
        if (ch >= 32u && ch <= 126u) push_event(h, 7u, mods, (int32_t)ch, 0);
        return;
    }
    uint32_t ch = h->xkb.state_key_get_utf32(h->xkb_state, kc);
    if (ch >= 32u && ch != 127u && ch <= 0x10FFFFu &&
        !(ch >= 0xD800u && ch <= 0xDFFFu) && !(ch >= 0xF700u && ch <= 0xF8FFu)) {
        push_event(h, 8u, mods, (int32_t)ch, 0);
    }
}

static void kbd_modifiers(void *data, struct wl_keyboard *keyboard, uint32_t serial,
                          uint32_t depressed, uint32_t latched, uint32_t locked, uint32_t group) {
    (void)keyboard;
    (void)serial;
    MlHost *h = (MlHost *)data;
    if (h && h->xkb_state)
        (void)h->xkb.state_update_mask(h->xkb_state, depressed, latched, locked, 0, 0, 0, 0, group);
}

static void kbd_repeat_info(void *data, struct wl_keyboard *keyboard, int32_t rate, int32_t delay) {
    (void)data;
    (void)keyboard;
    (void)rate;
    (void)delay;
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
    } else if (!(caps & WL_SEAT_CAPABILITY_POINTER) && h->ptr) {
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
}

static void seat_name(void *data, struct wl_seat *seat, const char *name) {
    (void)data;
    (void)seat;
    (void)name;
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
                                                      h->if_compositor, 4u, version);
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
    }
}

static void reg_global_remove(void *data, struct wl_registry *registry, uint32_t name) {
    (void)data;
    (void)registry;
    (void)name;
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

#undef LOAD_WL_FN
#undef LOAD_WL_IF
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
    h->xkb_ctx = h->xkb.context_new(0);
    return h->xkb_ctx != NULL;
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
    /* done_face is optional on cleanup paths but normally present. */
    (void)load_fn(h->ft_lib, "FT_Done_Face", &h->ft.done_face, sizeof(h->ft.done_face));

    if (h->ft.init_freetype(&h->ft_library) != 0) {
        h->ft_library = NULL;
        return 0;
    }

    for (uint32_t f = 0; f < ML_FACE_COUNT; f++) {
        char path[512];
        if (!find_face_path(f, path, sizeof(path))) continue;
        void *face = NULL;
        if (h->ft.new_face(h->ft_library, path, 0, &face) == 0 && face)
            h->faces[f] = face;
    }
    return h->faces[0] != NULL;
}

/* -------------------------------------------------------------------------- */
/* UTF-8 + glyph cache                                                        */
/* -------------------------------------------------------------------------- */

static uint32_t utf8_next(const uint8_t *s, uint64_t len, uint64_t *pos) {
    uint64_t i = *pos;
    if (i >= len) return 0;
    uint8_t c = s[i];
    if (c < 0x80u) {
        *pos = i + 1u;
        return c;
    }
    uint32_t cp = 0xFFFDu;
    uint64_t need = 0;
    if ((c & 0xE0u) == 0xC0u) { cp = (uint32_t)(c & 0x1Fu); need = 1; }
    else if ((c & 0xF0u) == 0xE0u) { cp = (uint32_t)(c & 0x0Fu); need = 2; }
    else if ((c & 0xF8u) == 0xF0u) { cp = (uint32_t)(c & 0x07u); need = 3; }
    else {
        *pos = i + 1u;
        return 0xFFFDu;
    }
    if (i + need >= len) {
        *pos = len;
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
    *pos = i + need + 1u;
    return cp;
}

static uint32_t quantize_size(float size_px) {
    if (!(size_px > 0.0f)) size_px = 12.0f;
    if (size_px > 64.0f) size_px = 64.0f;
    if (size_px < 1.0f) size_px = 1.0f;
    long q = lroundf(size_px * 64.0f);
    if (q < 64L) q = 64L;
    if (q > 4096L) q = 4096L;
    return (uint32_t)q;
}

static uint32_t glyph_hash(uint32_t cp, uint32_t size_q, uint8_t face) {
    uint32_t x = cp * 2654435761u;
    x ^= size_q * 40503u;
    x ^= (uint32_t)face * 2246822519u;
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

static MlGlyph *glyph_find(MlHost *h, uint32_t cp, uint32_t size_q, uint8_t face) {
    uint32_t idx = glyph_hash(cp, size_q, face) & (ML_GLYPH_CAP - 1u);
    for (uint32_t n = 0; n < ML_GLYPH_CAP; n++) {
        MlGlyph *e = &h->glyphs[(idx + n) & (ML_GLYPH_CAP - 1u)];
        if (!e->valid) return NULL;
        if (e->cp == cp && e->size_q == size_q && e->face == face) return e;
    }
    return NULL;
}

static MlGlyph *glyph_insert(MlHost *h, uint32_t cp, uint32_t size_q, uint8_t face,
                             int32_t advance_fx, int16_t w, int16_t hgt, int16_t left,
                             int16_t top, uint16_t len, uint32_t off) {
    if (h->glyph_count >= ML_GLYPH_CAP) glyph_clear(h);
    uint32_t idx = glyph_hash(cp, size_q, face) & (ML_GLYPH_CAP - 1u);
    for (uint32_t n = 0; n < ML_GLYPH_CAP; n++) {
        MlGlyph *e = &h->glyphs[(idx + n) & (ML_GLYPH_CAP - 1u)];
        if (!e->valid) {
            e->cp = cp;
            e->size_q = size_q;
            e->off = off;
            e->advance_fx = advance_fx;
            e->w = w;
            e->h = hgt;
            e->left = left;
            e->top = top;
            e->len = len;
            e->face = face;
            e->valid = 1u;
            h->glyph_count++;
            return e;
        }
    }
    return NULL;
}

static uint32_t storage_alloc(MlHost *h, uint32_t len) {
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
    MlGlyph *found = glyph_find(h, cp, size_q, face);
    if (found) return found;

    if (!h->ft_library || !h->faces[0]) return NULL;
    void *ftface = h->faces[face < ML_FACE_COUNT ? face : 0u];
    if (!ftface) ftface = h->faces[0];
    if (!ftface) return NULL;

    if (h->ft.set_char_size(ftface, 0, (long)size_q, 72u, 72u) != 0) return NULL;
    unsigned int gid = h->ft.get_char_index(ftface, cp);
    if (gid == 0u && ftface != h->faces[0]) {
        ftface = h->faces[0];
        if (h->ft.set_char_size(ftface, 0, (long)size_q, 72u, 72u) != 0) return NULL;
        gid = h->ft.get_char_index(ftface, cp);
    }
    if (gid == 0u) return NULL;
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
        return glyph_insert(h, cp, size_q, face, adv, 0, 0, 0, 0, 0u, 0u);
    }
    uint32_t len = (uint32_t)(bw * bh);
    if (len > 65535u) return NULL;
    uint32_t off = storage_alloc(h, len);
    if (off == UINT32_MAX) return NULL;
    /* storage_alloc may have cleared the cache; find slot after allocation. */
    for (int32_t y = 0; y < bh; y++) {
        const uint8_t *src = bm->buffer + (size_t)y * (size_t)bm->pitch;
        memcpy(h->arena + off + (uint32_t)(y * bw), src, (size_t)bw);
    }
    return glyph_insert(h, cp, size_q, face, adv, (int16_t)bw, (int16_t)bh,
                        (int16_t)slot->bitmap_left, (int16_t)slot->bitmap_top, (uint16_t)len, off);
}

/* -------------------------------------------------------------------------- */
/* Color and rasterization                                                    */
/* -------------------------------------------------------------------------- */

static inline uint32_t premul_argb(uint32_t argb) {
    uint32_t a = argb >> 24;
    if (a == 255u) return argb;
    if (a == 0u) return 0u;
    uint32_t r = ((argb >> 16) & 255u) * a / 255u;
    uint32_t g = ((argb >> 8) & 255u) * a / 255u;
    uint32_t b = (argb & 255u) * a / 255u;
    return (a << 24) | (r << 16) | (g << 8) | b;
}

static inline uint32_t blend_pixel(uint32_t dst, uint32_t sr, uint32_t sg, uint32_t sb,
                                   uint32_t sa) {
    if (sa == 0u) return dst;
    if (sa >= 255u) {
        uint32_t da = dst >> 24;
        if (da == 255u) return 0xFF000000u | (sr << 16) | (sg << 8) | sb;
    }
    uint32_t da = dst >> 24;
    uint32_t dr = (dst >> 16) & 255u;
    uint32_t dg = (dst >> 8) & 255u;
    uint32_t db = dst & 255u;
    uint32_t inv = 255u - sa;
    uint32_t oa = sa + (da * inv + 127u) / 255u;
    uint32_t or_ = (sr * sa + dr * inv + 127u) / 255u;
    uint32_t og = (sg * sa + dg * inv + 127u) / 255u;
    uint32_t ob = (sb * sa + db * inv + 127u) / 255u;
    return (oa << 24) | (or_ << 16) | (og << 8) | ob;
}

static MlRect clip_current(MlHost *h) {
    if (!h || h->clip_depth <= 0) {
        MlRect r = { 0, 0, 0, 0 };
        return r;
    }
    return h->clips[h->clip_depth - 1];
}

static void fill_span(MlHost *h, int32_t y, int32_t x0, int32_t x1, uint32_t argb) {
    if (!h || !h->pixels || y < 0 || (uint32_t)y >= h->bh) return;
    MlRect clip = clip_current(h);
    if (clip.w <= 0 || clip.h <= 0) return;
    if (y < clip.y || y >= clip.y + clip.h) return;
    if (x0 < clip.x) x0 = clip.x;
    if (x1 > clip.x + clip.w - 1) x1 = clip.x + clip.w - 1;
    if (x0 > x1) return;
    if (x0 < 0) x0 = 0;
    if (x1 >= (int32_t)h->bw) x1 = (int32_t)h->bw - 1;
    if (x0 > x1) return;

    uint32_t *row = h->pixels + (size_t)y * (size_t)h->bw;
    uint32_t sa = argb >> 24;
    if (sa == 255u) {
        uint32_t v = 0xFF000000u | (argb & 0x00FFFFFFu);
        for (int32_t x = x0; x <= x1; x++) row[x] = v;
        return;
    }
    if (sa == 0u) return;
    uint32_t sr = (argb >> 16) & 255u;
    uint32_t sg = (argb >> 8) & 255u;
    uint32_t sb = argb & 255u;
    for (int32_t x = x0; x <= x1; x++) row[x] = blend_pixel(row[x], sr, sg, sb, sa);
}

static void fill_rect_raw(MlHost *h, int32_t x, int32_t y, int32_t w, int32_t hgt,
                          uint32_t argb, int32_t radius) {
    if (!h || !h->pixels || w <= 0 || hgt <= 0) return;
    MlRect clip = clip_current(h);
    if (clip.w <= 0 || clip.h <= 0) return;
    int32_t x0 = x < clip.x ? clip.x : x;
    int32_t y0 = y < clip.y ? clip.y : y;
    int32_t x1 = x + w - 1;
    if (x1 > clip.x + clip.w - 1) x1 = clip.x + clip.w - 1;
    int32_t y1 = y + hgt - 1;
    if (y1 > clip.y + clip.h - 1) y1 = clip.y + clip.h - 1;
    if (x0 > x1 || y0 > y1) return;

    uint32_t sa = argb >> 24;
    if (sa == 0u) return;

    if (radius <= 0) {
        if (sa == 255u) {
            uint32_t v = 0xFF000000u | (argb & 0x00FFFFFFu);
            for (int32_t yy = y0; yy <= y1; yy++) {
                uint32_t *row = h->pixels + (size_t)yy * (size_t)h->bw;
                for (int32_t xx = x0; xx <= x1; xx++) row[xx] = v;
            }
        } else {
            uint32_t sr = (argb >> 16) & 255u;
            uint32_t sg = (argb >> 8) & 255u;
            uint32_t sb = argb & 255u;
            for (int32_t yy = y0; yy <= y1; yy++) {
                uint32_t *row = h->pixels + (size_t)yy * (size_t)h->bw;
                for (int32_t xx = x0; xx <= x1; xx++)
                    row[xx] = blend_pixel(row[xx], sr, sg, sb, sa);
            }
        }
        return;
    }

    int32_t r = radius;
    int32_t maxr = (w < hgt ? w : hgt) / 2;
    if (r > maxr) r = maxr;
    if (r <= 0) {
        fill_rect_raw(h, x, y, w, hgt, argb, 0);
        return;
    }
    double r2 = (double)r * (double)r;
    for (int32_t yy = y0; yy <= y1; yy++) {
        double cy = (double)yy + 0.5;
        double inset = 0.0;
        double dy = 0.0;
        int in_corner = 0;
        if (cy < (double)y + (double)r) {
            dy = (double)y + (double)r - cy;
            in_corner = 1;
        } else if (cy > (double)(y + hgt) - (double)r) {
            dy = cy - ((double)(y + hgt) - (double)r);
            in_corner = 1;
        }
        if (in_corner) {
            double val = r2 - dy * dy;
            inset = val > 0.0 ? (double)r - sqrt(val) : (double)r;
        }
        int32_t sx0 = x;
        int32_t sx1 = x + w - 1;
        if (inset > 0.0) {
            double f0 = (double)x + inset;
            double f1 = (double)(x + w) - inset;
            sx0 = (int32_t)ceil(f0 - 0.5);
            sx1 = (int32_t)floor(f1 - 0.5);
        }
        fill_span(h, yy, sx0, sx1, argb);
    }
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
    uint32_t adv = (size_q + 64u) / 128u; /* ~0.5 em, in pixels */
    if (adv < 1u) adv = 1u;
    return adv;
}

static void draw_fallback_glyph(MlHost *h, uint32_t cp, int32_t *pen_fx, int32_t baseline,
                                uint32_t size_q, uint32_t fg) {
    uint32_t adv = fallback_advance_q(size_q);
    int32_t adv_fx = (int32_t)(adv * 64u);
    if (cp < 32u || cp > 126u) cp = '?';
    const uint8_t *glyph = k_fallback_font[cp - 32u];

    int32_t gw = (int32_t)adv;
    int32_t gh = (int32_t)(size_q / 64u);
    if (gh < 1) gh = 1;
    int32_t x = *pen_fx >> 6;
    int32_t y = baseline - gh;
    uint32_t sa = fg >> 24;
    if (sa != 0u) {
        uint32_t sr = (fg >> 16) & 255u;
        uint32_t sg = (fg >> 8) & 255u;
        uint32_t sb = fg & 255u;
        MlRect clip = clip_current(h);
        if (clip.w > 0 && clip.h > 0) {
            for (int32_t dy = 0; dy < gh; dy++) {
                int32_t sy = (int32_t)(((int64_t)dy * 16) / gh);
                if (sy < 0) sy = 0;
                if (sy > 15) sy = 15;
                uint8_t rowbits = glyph[sy];
                int32_t py = y + dy;
                if (py < clip.y || py >= clip.y + clip.h) continue;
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
        if (h->buffer) proxy_destroy_req(h, (struct wl_proxy *)h->buffer, WL_BUFFER_DESTROY);
        for (int i = 0; i < 4; i++) {
            if (h->retired[i].used && h->retired[i].buffer) {
                proxy_destroy_req(h, (struct wl_proxy *)h->retired[i].buffer, WL_BUFFER_DESTROY);
                h->retired[i].buffer = NULL;
            }
        }
        if (h->deco_mgr) proxy_destroy_req(h, (struct wl_proxy *)h->deco_mgr, ZXDG_DECORATION_MANAGER_DESTROY);
        if (h->wm_base) proxy_destroy_req(h, (struct wl_proxy *)h->wm_base, XDG_WM_BASE_DESTROY);
        if (h->seat) {
            if (h->wl.proxy_get_version((struct wl_proxy *)h->seat) >= 5u)
                proxy_destroy_req(h, (struct wl_proxy *)h->seat, WL_SEAT_RELEASE);
            else
                h->wl.proxy_destroy((struct wl_proxy *)h->seat);
        }
        if (h->shm) h->wl.proxy_destroy((struct wl_proxy *)h->shm);
        if (h->comp) h->wl.proxy_destroy((struct wl_proxy *)h->comp);
        if (h->registry) h->wl.proxy_destroy((struct wl_proxy *)h->registry);
        (void)h->wl.display_flush(h->dpy);
        }
        h->wl.display_disconnect(h->dpy);
    }
    for (int i = 0; i < 4; i++) {
        if (h->retired[i].used) {
            h->retired[i].buffer = NULL;
            if (h->retired[i].map) munmap(h->retired[i].map, h->retired[i].size);
            h->retired[i].map = NULL;
            h->retired[i].used = 0;
        }
    }
    if (h->map) munmap(h->map, h->map_size);

    if (h->xkb_state && h->xkb.state_unref) h->xkb.state_unref(h->xkb_state);
    if (h->xkb_map && h->xkb.keymap_unref) h->xkb.keymap_unref(h->xkb_map);
    if (h->xkb_ctx && h->xkb.context_unref) h->xkb.context_unref(h->xkb_ctx);
    if (h->xkb_lib) dlclose(h->xkb_lib);

    if (h->ft_library && h->ft.done_freetype) {
        for (uint32_t f = 0; f < ML_FACE_COUNT; f++) {
            if (h->faces[f] && h->ft.done_face) h->ft.done_face(h->faces[f]);
        }
        h->ft.done_freetype(h->ft_library);
    }
    if (h->ft_lib) dlclose(h->ft_lib);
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

    if (!ensure_buffer(host)) goto fail;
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

int32_t ml_host_poll(uint64_t host, int32_t timeout_ms, MlEvent *out_buf, uint32_t cap) {
    MlHost *h = (MlHost *)(uintptr_t)host;
    if (!h) return 0;
    if (h->q_count == 0u && !h->dead) {
        (void)pump_once(h, timeout_ms, 1);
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

void ml_host_begin_frame(uint64_t host, uint32_t bg_argb) {
    MlHost *h = (MlHost *)(uintptr_t)host;
    if (!h) return;
    if (!ensure_buffer(h)) return;
    if (!h->pixels) return;
    h->clip_depth = 1;
    h->clips[0].x = 0;
    h->clips[0].y = 0;
    h->clips[0].w = (int32_t)h->bw;
    h->clips[0].h = (int32_t)h->bh;
    size_t count = (size_t)h->bw * (size_t)h->bh;
    if ((bg_argb >> 24) == 255u) {
        uint32_t v = 0xFF000000u | (bg_argb & 0x00FFFFFFu);
        for (size_t i = 0; i < count; i++) h->pixels[i] = v;
    } else {
        uint32_t v = premul_argb(bg_argb);
        for (size_t i = 0; i < count; i++) h->pixels[i] = v;
    }
}

void ml_host_clip_push(uint64_t host, int32_t x, int32_t y, int32_t w, int32_t hgt) {
    MlHost *h = (MlHost *)(uintptr_t)host;
    if (!h) return;
    if (w < 0) { x += w; w = -w; }
    if (hgt < 0) { y += hgt; hgt = -hgt; }
    MlRect parent = h->clip_depth > 0 ? h->clips[h->clip_depth - 1] : (MlRect){ 0, 0, (int32_t)h->w, (int32_t)h->h };
    MlRect n;
    int32_t px0 = parent.x;
    int32_t py0 = parent.y;
    int32_t px1 = parent.x + parent.w;
    int32_t py1 = parent.y + parent.h;
    int32_t nx0 = x;
    int32_t ny0 = y;
    int32_t nx1 = x + w;
    int32_t ny1 = y + hgt;
    if (nx0 < px0) nx0 = px0;
    if (ny0 < py0) ny0 = py0;
    if (nx1 > px1) nx1 = px1;
    if (ny1 > py1) ny1 = py1;
    if (nx1 < nx0) nx1 = nx0;
    if (ny1 < ny0) ny1 = ny0;
    n.x = nx0;
    n.y = ny0;
    n.w = nx1 - nx0;
    n.h = ny1 - ny0;
    if (h->clip_depth <= 0) {
        h->clips[0] = n;
        h->clip_depth = 1;
        return;
    }
    if (h->clip_depth >= ML_CLIP_DEPTH) {
        h->clips[ML_CLIP_DEPTH - 1] = n;
        return;
    }
    h->clips[h->clip_depth++] = n;
}

void ml_host_clip_pop(uint64_t host) {
    MlHost *h = (MlHost *)(uintptr_t)host;
    if (!h) return;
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
    if (border_w > 0 && border_argb != 0u) {
        int32_t bw = border_w;
        if (bw > w / 2) bw = w / 2;
        if (bw > hgt / 2) bw = hgt / 2;
        fill_rect_raw(h, x, y, w, hgt, border_argb, radius);
        if (bw > 0) {
            int32_t ir = radius > bw ? radius - bw : 0;
            fill_rect_raw(h, x + bw, y + bw, w - 2 * bw, hgt - 2 * bw, fill_argb, ir);
        }
    } else {
        fill_rect_raw(h, x, y, w, hgt, fill_argb, radius);
    }
}

static int32_t fallback_measure(const uint8_t *utf8, uint64_t len, float size_px) {
    uint32_t size_q = quantize_size(size_px);
    uint32_t adv = fallback_advance_q(size_q);
    if (!utf8 || len == 0u) return 0;
    uint64_t pos = 0;
    int64_t total = 0;
    while (pos < len) {
        (void)utf8_next(utf8, len, &pos);
        total += (int64_t)adv * 64;
    }
    int64_t px = (total + 32) / 64;
    if (px > INT32_MAX) px = INT32_MAX;
    return (int32_t)px;
}

int32_t ml_host_measure_text(uint64_t host, const uint8_t *utf8, uint64_t len,
                             float size_px, uint32_t face) {
    MlHost *h = (MlHost *)(uintptr_t)host;
    if (!utf8 || len == 0u) return 0;
    uint32_t size_q = quantize_size(size_px);
    if (face >= ML_FACE_COUNT) face = 0u;
    int use_ft = h && ensure_fonts(h);
    if (!use_ft) return fallback_measure(utf8, len, size_px);

    int64_t pen = 0;
    uint64_t pos = 0;
    while (pos < len) {
        uint32_t cp = utf8_next(utf8, len, &pos);
        if (!cp) break;
        if (cp == '\n' || cp == '\r') continue;
        MlGlyph *g = glyph_get(h, cp, size_q, (uint8_t)face);
        if (g) pen += g->advance_fx;
        else pen += (int64_t)fallback_advance_q(size_q) * 64;
    }
    int64_t px = (pen + 32) / 64;
    if (px > INT32_MAX) px = INT32_MAX;
    if (px < 0) px = 0;
    return (int32_t)px;
}

int32_t ml_host_draw_text(uint64_t host, int32_t x, int32_t y, const uint8_t *utf8,
                          uint64_t len, float size_px, uint32_t face, uint32_t fg_argb) {
    MlHost *h = (MlHost *)(uintptr_t)host;
    if (!utf8 || len == 0u) return 0;
    if (!h || !h->pixels) return fallback_measure(utf8, len, size_px);
    uint32_t size_q = quantize_size(size_px);
    if (face >= ML_FACE_COUNT) face = 0u;
    int use_ft = ensure_fonts(h);
    int32_t ascent = (int32_t)lroundf((float)size_q / 64.0f * 0.8f);
    int32_t baseline = y + ascent;
    int64_t pen_fx = (int64_t)x * 64;

    uint64_t pos = 0;
    while (pos < len) {
        uint32_t cp = utf8_next(utf8, len, &pos);
        if (!cp) break;
        if (cp == '\n' || cp == '\r') continue;
        if (use_ft) {
            MlGlyph *g = glyph_get(h, cp, size_q, (uint8_t)face);
            if (g) {
                if (g->len > 0u && g->w > 0 && g->h > 0) {
                    int32_t gx = (int32_t)(pen_fx >> 6) + g->left;
                    int32_t gy = baseline - g->top;
                    uint32_t sa = fg_argb >> 24;
                    if (sa != 0u) {
                        uint32_t sr = (fg_argb >> 16) & 255u;
                        uint32_t sg = (fg_argb >> 8) & 255u;
                        uint32_t sb = fg_argb & 255u;
                        MlRect clip = clip_current(h);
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
                                    row[px] = blend_pixel(row[px], sr, sg, sb, a);
                                }
                            }
                        }
                    }
                }
                pen_fx += g->advance_fx;
                continue;
            }
            /* No FreeType glyph: use the built-in bitmap fallback. */
            int32_t pf = (int32_t)pen_fx;
            draw_fallback_glyph(h, cp, &pf, baseline, size_q, fg_argb);
            pen_fx = pf;
        } else {
            int32_t pf = (int32_t)pen_fx;
            draw_fallback_glyph(h, cp, &pf, baseline, size_q, fg_argb);
            pen_fx = pf;
        }
    }
    int64_t end_px = (pen_fx - (int64_t)x * 64 + 32) / 64;
    if (end_px > INT32_MAX) end_px = INT32_MAX;
    if (end_px < 0) end_px = 0;
    return (int32_t)end_px;
}

int32_t ml_host_present(uint64_t host) {
    MlHost *h = (MlHost *)(uintptr_t)host;
    if (!h || h->dead || !h->dpy || !h->surface) return 0;
    if (h->busy) {
        wait_release(h, 100);
        if (h->busy) return 0;
    }
    if (!ensure_buffer(h)) return 0;
    uint32_t sver = h->wl.proxy_get_version((struct wl_proxy *)h->surface);
    (void)h->wl.proxy_marshal_flags((struct wl_proxy *)h->surface, WL_SURFACE_ATTACH, NULL,
                                    sver, 0u, h->buffer, 0, 0);
    (void)h->wl.proxy_marshal_flags((struct wl_proxy *)h->surface, WL_SURFACE_DAMAGE, NULL,
                                    sver, 0u, 0, 0, (int32_t)h->bw, (int32_t)h->bh);
    (void)h->wl.proxy_marshal_flags((struct wl_proxy *)h->surface, WL_SURFACE_COMMIT, NULL,
                                    sver, 0u);
    h->busy = 1;
    if (!flush_or_wait(h, 50)) return 0;
    return 1;
}
