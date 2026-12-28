    // Runs before onCreate, so the game can read its files folder from the start.
    @Override
    protected void attachBaseContext(Context base) {
        super.attachBaseContext(base);
        Native.init(this, base.getFilesDir().getAbsolutePath(),
                    base.getResources().getDisplayMetrics().density);
    }

    // Sends the screen density and the pixels that the status bar, the
    // navigation bar and any camera cutout cover at each edge.
    @SuppressWarnings("deprecation")
    static void sendMetrics(View v, WindowInsets insets) {
        int left, top, right, bottom;
        if (Build.VERSION.SDK_INT >= 30) {
            Insets i = insets.getInsets(WindowInsets.Type.systemBars() | WindowInsets.Type.displayCutout());
            left = i.left;
            top = i.top;
            right = i.right;
            bottom = i.bottom;
        } else {
            left = insets.getSystemWindowInsetLeft();
            top = insets.getSystemWindowInsetTop();
            right = insets.getSystemWindowInsetRight();
            bottom = insets.getSystemWindowInsetBottom();
            DisplayCutout cutout = Build.VERSION.SDK_INT >= 28 ? insets.getDisplayCutout() : null;
            if (cutout != null) {
                left = Math.max(left, cutout.getSafeInsetLeft());
                top = Math.max(top, cutout.getSafeInsetTop());
                right = Math.max(right, cutout.getSafeInsetRight());
                bottom = Math.max(bottom, cutout.getSafeInsetBottom());
            }
        }
        Native.metrics(v.getResources().getDisplayMetrics().density, left, top, right, bottom);
    }

    // The screen density can change while the game runs.
    @Override
    public void onConfigurationChanged(Configuration config) {
        super.onConfigurationChanged(config);
        ((View) view.getParent()).requestApplyInsets();
    }

    // Called from Rust: plat::haptic().
    public void haptic() {
        runOnUiThread(new Runnable() {
                @Override
                public void run() {
                    view.performHapticFeedback(HapticFeedbackConstants.LONG_PRESS);
                }
            });
    }

    // Draw under the status bar, the navigation bar and the camera cutout.
    // Android 15 and later do this by themselves.
    @SuppressWarnings("deprecation")
    private void drawEdgeToEdge() {
        Window window = getWindow();
        if (Build.VERSION.SDK_INT >= 28) {
            window.getAttributes().layoutInDisplayCutoutMode = Build.VERSION.SDK_INT >= 30
                ? LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_ALWAYS
                : LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_SHORT_EDGES;
        }
        if (Build.VERSION.SDK_INT >= 30) {
            window.setDecorFitsSystemWindows(false);
        } else {
            window.getDecorView().setSystemUiVisibility(
                View.SYSTEM_UI_FLAG_LAYOUT_STABLE
                | View.SYSTEM_UI_FLAG_LAYOUT_FULLSCREEN
                | View.SYSTEM_UI_FLAG_LAYOUT_HIDE_NAVIGATION);
        }
        window.setStatusBarColor(Color.TRANSPARENT);
        window.setNavigationBarColor(Color.TRANSPARENT);
        if (Build.VERSION.SDK_INT >= 29) {
            window.setStatusBarContrastEnforced(false);
            window.setNavigationBarContrastEnforced(false);
        }
    }

    // From Android 13 on, Back comes through this callback and not as a key.
    // Hand it to the game as a press of the Back key either way.
    private void sendBackToGame() {
        if (Build.VERSION.SDK_INT >= 33) {
            getOnBackInvokedDispatcher().registerOnBackInvokedCallback(
                OnBackInvokedDispatcher.PRIORITY_DEFAULT,
                new OnBackInvokedCallback() {
                    @Override
                    public void onBackInvoked() {
                        QuadNative.surfaceOnKeyDown(KeyEvent.KEYCODE_BACK);
                        QuadNative.surfaceOnKeyUp(KeyEvent.KEYCODE_BACK);
                    }
                });
        }
    }

    // Android gives a surface that states no frame rate 60 frames a second,
    // even on a faster screen. While things move, ask for the fastest rate the
    // screen has at this size. A surface that asks holds the screen at that
    // rate as long as it shows, drawn or not, so take the wish back after.
    // The game outlives an activity, so this must too.
    private static boolean fast = true;

    // Called from Rust: plat::fast_screen().
    public void fastScreen() {
        setFast(true);
    }

    public void calmScreen() {
        setFast(false);
    }

    private void setFast(final boolean on) {
        runOnUiThread(new Runnable() {
                @Override
                public void run() {
                    fast = on;
                    if (Build.VERSION.SDK_INT >= 30) {
                        askForRate(view.getHolder());
                    }
                }
            });
    }

    private void askForRate(SurfaceHolder holder) {
        try {
            float best = 0;
            if (fast) {
                Display display = getDisplay();
                Display.Mode now = display.getMode();
                best = now.getRefreshRate();
                for (Display.Mode mode : display.getSupportedModes()) {
                    if (mode.getPhysicalWidth() == now.getPhysicalWidth()
                        && mode.getPhysicalHeight() == now.getPhysicalHeight()) {
                        best = Math.max(best, mode.getRefreshRate());
                    }
                }
            }
            // Zero takes back what was asked.
            holder.getSurface().setFrameRate(best, Surface.FRAME_RATE_COMPATIBILITY_DEFAULT);
        } catch (RuntimeException e) {
            // No display or no surface right now. The next change asks again.
        }
    }

    private void askForFastFrames() {
        if (Build.VERSION.SDK_INT < 30) {
            return;
        }
        view.getHolder().addCallback(new SurfaceHolder.Callback() {
                @Override
                public void surfaceCreated(SurfaceHolder holder) {
                    askForRate(holder);
                }

                @Override
                public void surfaceChanged(SurfaceHolder holder, int format, int width, int height) {
                    askForRate(holder);
                }

                @Override
                public void surfaceDestroyed(SurfaceHolder holder) {
                }
            });
    }

    // Hands each touch straight to the game: plat::take_touches(). miniquad's
    // own touch messages wait in a queue behind its frame requests, so the
    // board would trail the finger.
    private final int[] viewAt = new int[2];

    @Override
    public boolean dispatchTouchEvent(MotionEvent event) {
        int action = event.getActionMasked();
        if (action == MotionEvent.ACTION_DOWN) {
            // Send each move as it happens, not saved up for the next frame.
            view.requestUnbufferedDispatch(event);
        }
        view.getLocationInWindow(viewAt);
        switch (action) {
        case MotionEvent.ACTION_DOWN:
        case MotionEvent.ACTION_POINTER_DOWN:
            sendTouch(0, event, event.getActionIndex());
            break;
        case MotionEvent.ACTION_MOVE:
            for (int i = 0; i < event.getPointerCount(); i++) {
                sendTouch(1, event, i);
            }
            break;
        case MotionEvent.ACTION_UP:
        case MotionEvent.ACTION_POINTER_UP:
            sendTouch(2, event, event.getActionIndex());
            break;
        case MotionEvent.ACTION_CANCEL:
            Native.touch(3, 0, 0, 0);
            break;
        default:
            return super.dispatchTouchEvent(event);
        }
        Native.touchEnd();
        return super.dispatchTouchEvent(event);
    }

    private void sendTouch(int kind, MotionEvent event, int i) {
        Native.touch(kind, event.getPointerId(i), event.getX(i) - viewAt[0], event.getY(i) - viewAt[1]);
    }
