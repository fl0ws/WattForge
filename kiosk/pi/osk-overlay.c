/* osk-overlay.so: makes squeekboard draw in the layer-shell "overlay" layer instead of "top".
 *
 * Why: Chromium's kiosk mode is a fullscreen window, and sway hides the "top" layer while a
 * window is fullscreen, so the on-screen keyboard popped up invisibly (it only reserved its space).
 * "overlay" stays above fullscreen (WattForge OS's corner uses it too). Squeekboard has no setting
 * for the layer, so this preload rewrites that one request:
 *   LD_PRELOAD=~/wfos/osk-overlay.so squeekboard
 * Every other Wayland request is passed on unchanged (same argument handling as libwayland's own
 * wl_proxy_marshal_flags). Built by install.sh: gcc -O2 -shared -fPIC -o osk-overlay.so osk-overlay.c
 */
#include <stdarg.h>
#include <stdint.h>
#include <string.h>
#include <wayland-client-core.h>

#define MAX_ARGS 20 /* WL_CLOSURE_MAX_ARGS */

struct wl_proxy *wl_proxy_marshal_flags(struct wl_proxy *proxy, uint32_t opcode,
                                        const struct wl_interface *interface, uint32_t version,
                                        uint32_t flags, ...) {
    union wl_argument args[MAX_ARGS];
    const struct wl_interface *own = wl_proxy_get_interface(proxy);
    const char *sig = own->methods[opcode].signature;
    va_list ap;
    int n = 0;

    memset(args, 0, sizeof args);
    va_start(ap, flags);
    for (; *sig && n < MAX_ARGS; sig++) {
        switch (*sig) {
        case 'i': args[n++].i = va_arg(ap, int32_t); break;
        case 'u': args[n++].u = va_arg(ap, uint32_t); break;
        case 'f': args[n++].f = va_arg(ap, wl_fixed_t); break;
        case 's': args[n++].s = va_arg(ap, const char *); break;
        case 'o': args[n++].o = va_arg(ap, struct wl_object *); break;
        case 'n': args[n++].o = va_arg(ap, struct wl_object *); break;
        case 'a': args[n++].a = va_arg(ap, struct wl_array *); break;
        case 'h': args[n++].h = va_arg(ap, int32_t); break;
        default: break; /* '?' and the version digits */
        }
    }
    va_end(ap);

    /* zwlr_layer_shell_v1.get_layer_surface(new_id, surface, output, layer, namespace): top -> overlay */
    if (opcode == 0 && strcmp(own->name, "zwlr_layer_shell_v1") == 0 && args[3].u == 2)
        args[3].u = 3;

    return wl_proxy_marshal_array_flags(proxy, opcode, interface, version, flags, args);
}
