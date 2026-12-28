// The page's half of src/plat.rs. build.sh puts this after miniquad's loader in
// hypersweep.js, so the loader's names are in reach: `canvas`, `wasm_memory`
// and `miniquad_add_plugin`.

(function () {
    // The text that hs_read found, until hs_take hands it over.
    var held = new Uint8Array(0);
    var timer = 0;
    // The browser's news of the battery, if it gives any.
    var battery = null;

    // miniquad asks for WebGL with the defaults. Those smooth every edge by drawing each pixel four
    // times, keep a depth buffer, and mix the canvas with the page behind it. The game smooths its
    // own edges and needs none of that, and a laptop with two GPUs can use the small one.
    var get_context = canvas.getContext;
    canvas.getContext = function (kind) {
        return get_context.call(canvas, kind, {
            alpha: false, antialias: false, depth: false, stencil: false, powerPreference: "low-power",
        });
    };

    function bytes(ptr, len) {
        return new Uint8Array(wasm_memory.buffer, ptr, len);
    }

    // The game's two files, `config` and `save`, are entries in local storage.
    function key(ptr, len) {
        return "hypersweep." + new TextDecoder().decode(bytes(ptr, len));
    }

    miniquad_add_plugin({
        name: "hypersweep",
        // Must match hypersweep_crate_version in src/plat.rs.
        version: 2,

        register_plugin: function (imports) {
            var env = imports.env;

            // Local storage throws where the browser keeps none, as in some
            // private windows. The game then starts fresh each time.
            env.hs_read = function (name, name_len) {
                var text = null;
                try {
                    text = localStorage.getItem(key(name, name_len));
                } catch (e) {}
                if (text === null) {
                    return -1;
                }
                held = new TextEncoder().encode(text);
                return held.length;
            };
            env.hs_take = function (to) {
                bytes(to, held.length).set(held);
                held = new Uint8Array(0);
            };
            env.hs_write = function (name, name_len, text, text_len) {
                try {
                    localStorage.setItem(key(name, name_len), new TextDecoder().decode(bytes(text, text_len)));
                } catch (e) {}
            };
            env.hs_remove = function (name, name_len) {
                try {
                    localStorage.removeItem(key(name, name_len));
                } catch (e) {}
            };

            // The game sleeps between frames. This asks for one after a wait.
            env.hs_wake = function (ms) {
                clearTimeout(timer);
                timer = setTimeout(env.sapp_schedule_update, ms);
            };

            // A phone or tablet: the game starts with its touch controls.
            env.hs_coarse = function () {
                return window.matchMedia("(pointer: coarse)").matches ? 1 : 0;
            };

            env.hs_battery = function () {
                return (battery ? !battery.charging : env.hs_coarse()) ? 1 : 0;
            };

            env.hs_buzz = function () {
                if (navigator.vibrate) {
                    navigator.vibrate(15);
                }
            };
        },

        on_init: function () {
            // A right click flags a cell. It must not open the browser's menu.
            canvas.addEventListener("contextmenu", function (e) {
                e.preventDefault();
            });
            // Ctrl with + or - sets the game's text size. The browser's own
            // zoom would come on top of that.
            canvas.addEventListener("keydown", function (e) {
                if (e.ctrlKey && (e.code == "Equal" || e.code == "Minus")) {
                    e.preventDefault();
                }
            });
            // The game stops when the page loses the focus and sleeps, so tell it to look.
            ["focus", "blur"].forEach(function (name) {
                window.addEventListener(name, function () {
                    // Before the game runs there is nothing to draw.
                    if (window.blocking_event_loop) {
                        importObject.env.sapp_schedule_update();
                    }
                });
            });
            if (navigator.getBattery) {
                navigator.getBattery().then(function (b) { battery = b; }, function () {});
            }
            // A drag that leaves the page still ends when the button comes up.
            canvas.addEventListener("pointerdown", function (e) {
                canvas.setPointerCapture(e.pointerId);
            });
        },
    });
})();
