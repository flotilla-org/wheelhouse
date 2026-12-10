# Liquid Glass vs backdrop blur for floating pills (researched 2026-12-10)

Question: a View can float a rounded pill of icon buttons in its corner, like the iOS Reddit app's
search/filter/overflow capsule. Should Wheelhouse draw it as Apple-style "Liquid Glass" with a
shader, as a plain backdrop blur, or as something cheaper, and what does each cost?

Facts below were read from primary sources on 2026-12-10: Apple's DocC JSON behind the HIG and
developer docs, WWDC25 session transcripts, shader source from the repos named, KWin source, Arm's
SIGGRAPH 2015 slides and notes, Microsoft Learn, and this repo. **[secondary]** marks a claim
taken from press coverage because no first-party page was found. **[estimate]** marks arithmetic
of mine that has not been measured.

---

## Summary

Options, cheapest first. "Reads" are texture fetches per frame for an example pill of 112×40 pt
at 2× scale (224×80 px = 17,920 px) with a 24 px blur. The pill is drawn on the window stage.

| Mode | What it draws | Backdrop access | Passes | Reads (example) | Notes |
|---|---|---|---|---|---|
| `off` | opaque fill + border + shadow | none | 0 extra | 0 | Microsoft's and Apple's fallback for every "reduce" setting |
| `tint` | translucent fill (~60–80% alpha), 1 px inner rim highlight, drop shadow | none (alpha blend only) | 0 extra (SDF rect instances) | 0 | what Wheelhouse draws today with `background_blur` off |
| `blur` | separable Gaussian of the stage under the pill, then tint + rim + shadow | stage → scratch → stage | 2 | ≈1.2 M **[estimate]** | **already exists**: `dr_blur` / `R_PassKind_Blur` |
| `liquid` | `blur` + edge refraction (SDF-normal offset), Fresnel/specular rim, optional chromatic aberration | same as `blur`, with a wider margin | 2 if refraction is folded into the vertical pass, else 3 | ≈1.2 M + 18–54 k **[estimate]** | the refraction adds about 2–5% to the blur's reads |

Two findings settle most of the decision:

1. **The cost is in the blur and backdrop access, not in the glass shader.** The most thoroughly
   measured open implementation (Flutter `liquid_glass_renderer`) says "The unit of cost is the
   backdrop copy, not the glass widget". On a Pixel 10 it measured ≈165 mW for a plain blur
   element, ≈230 mW for blur-only "FakeGlass" and ≈335 mW for full refraction. Of that, ≈115 mW
   was Impeller's full-screen readback. Tuning the final shader's ALU "moved every scenario by
   less than run noise" ([performance audit](https://github.com/whynotmake-it/flutter_liquid_glass/blob/main/packages/liquid_glass_renderer/example/tool/results/performance-audit.md)).
   Refraction itself costs one extra backdrop fetch per pixel
   ([Kyant `Shaders.kt`](https://github.com/Kyant0/AndroidLiquidGlass/blob/kmp/backdrop/src/commonMain/kotlin/com/kyant/backdrop/internal/Shaders.kt)).
2. **Wheelhouse already pays the backdrop cost cheaply.** The OpenGL backend renders into an
   offscreen `GL_RGBA16F` stage, so the backdrop is already a texture. It already has an in-place
   rounded-rect separable blur bounded to the box plus its kernel margin
   (`native/src/render/opengl/render_opengl.c` `r_ogl_blur`; `native/src/shaders/blur.slang`).
   No full-screen readback happens, unlike Impeller.

**Recommendation.** Add a theme- and setting-controlled material `glass: off | tint | blur | liquid`:

- Default to `blur` on hardware GL.
- Default to `tint` when `GL_RENDERER` names a software rasterizer (llvmpipe, softpipe). KWin makes
  the same choice: its blur is off by default on software renderers and weak GPUs.
- Collapse every mode to `tint`, or to `off` where opacity matters, when the user asks for less
  transparency. Reduce motion should freeze any motion-driven highlight.

Build `liquid` as a small extension of the existing blur rather than a new pipeline. Add a lens
term (SDF → normal → offset where the vertical pass samples) and an analytic rim highlight. Skip
shape morphing and smooth-min merging until something needs them. Apple's own guidance limits
glass to the navigation layer, a few elements at a time, never glass on glass. A corner pill is
exactly that one case.

---

## 1. What Liquid Glass is, per Apple

### Role and placement
- HIG Materials: "Liquid Glass forms a distinct functional layer for controls and navigation
  elements — like tab bars and sidebars — that floats above the content layer". Also: "Don't use
  Liquid Glass in the content layer". The one exception is transient controls such as sliders and
  toggles while they are being activated
  ([HIG: Materials](https://developer.apple.com/design/human-interface-guidelines/materials), changelog: added 2025-06-09, updated 2025-09-09).
- "Use Liquid Glass effects sparingly … Limit these effects to the most important functional
  elements in your app" (same page).
- Meet Liquid Glass (WWDC25): "best reserved for the navigation layer that floats above the
  content of your app" and "always avoid glass on glass"
  ([WWDC25 219](https://developer.apple.com/videos/play/wwdc2025/219/)).
- Grouping icon buttons in one capsule is the intended pattern: "items grouped using the correct
  API will automatically update to share a background". Don't "group symbols with text"
  ([WWDC25 356, Get to know the new design system](https://developer.apple.com/videos/play/wwdc2025/356/)).
  Capsule = "a radius that's half the height of the container"; for phones, "use a capsule with
  extra margin to create space near the screen edge"; on iPad/Mac, use a shape concentric with
  the window edge (same session).

### Optical properties
- **Lensing:** "The primary way Liquid Glass visually defines itself is through something called
  Lensing … this new set of materials dynamically bends, shapes, and concentrates light in real
  time" (WWDC25 219, Dynamics chapter).
- **Size-dependent:** larger glass "casts deeper, richer shadows, has more pronounced lensing and
  refraction effects, and a softer scattering of light" (219, Adaptivity).
- **Specular highlights:** "Light sources … shine on the material producing highlights that respond
  to geometry … these lights move in space … in some cases, the lighting responds to device
  motion" (219, Principles).
- **Blur:** the regular variant "blurs and adjusts the luminosity of background content to maintain
  legibility" (HIG Materials). The developer article: "a material that blurs content behind it,
  reflects color and light of surrounding content, and reacts to touch and pointer interactions in
  real time" ([Applying Liquid Glass to custom views](https://developer.apple.com/documentation/swiftui/applying-liquid-glass-to-custom-views)).
- **Adaptivity:** "each layer continuously adapts based on what's behind it … it can also
  independently switch between light and dark". Small elements (nav bars, tab bars) flip between
  light and dark. Big ones (menus, sidebars) adapt but don't flip. Shadow opacity rises over text
  and falls over light solid backgrounds (219).
- **Tint:** "Selecting a color generates a range of tones that are mapped to content brightness
  underneath the tinted element". Tint is "only … to bring emphasis to primary elements" (219).
- **Layers:** "Liquid Glass is composed of a number of layers that work together" (219). Apple does
  not publish the render pipeline.

### Variants
- `Glass.regular` and `Glass.clear` (and `.identity`), with `.tint(_)` and `.interactive()`
  modifiers. Regular is the default, inside a `Capsule`
  ([`glassEffect(_:in:)`](https://developer.apple.com/documentation/swiftui/view/glasseffect(_:in:))).
- Clear "is highly translucent" and is only for "components that appear over visually rich
  backgrounds". If the content is bright, "consider adding a dark dimming layer of 35% opacity"
  (HIG Materials). The API doc says the same:
  ([`Glass.clear`](https://developer.apple.com/documentation/swiftui/glass/clear)), with example
  `.background(.black.opacity(0.3))`. 219: "Clear … does not have adaptive behaviors"; never mix
  the two.
- UIKit's equivalent is `UIGlassEffect`, "A visual effect that renders a glass material", used
  through `UIVisualEffectView` ([UIGlassEffect](https://developer.apple.com/documentation/uikit/uiglasseffect)).

### Merging and morphing
- `GlassEffectContainer`: "combines multiple Liquid Glass shapes into a single shape that can morph
  individual shapes into one another … As shapes near one another, their paths start to blend
  into one another. The higher the spacing, the sooner blending begins"
  ([GlassEffectContainer](https://developer.apple.com/documentation/swiftui/glasseffectcontainer)).
- Build a SwiftUI app (WWDC25 323): "glass can not sample other glass, so having nearby glass
  elements in different containers will result in inconsistent behavior. Using a glass container
  allows these elements to share their sampling region"
  ([WWDC25 323](https://developer.apple.com/videos/play/wwdc2025/323/)). In renderer terms, a
  container is one backdrop capture shared by several shapes.
- Performance: "Creating too many Liquid Glass effect containers … can degrade performance. Limit
  the use of Liquid Glass effects onscreen at the same time" (Applying Liquid Glass to custom
  views).

## 2. Accessibility, per Apple

- WWDC25 219: "Reduced Transparency, makes Liquid Glass frostier and obscures more of the content
  behind it. Increased contrast, makes elements predominantly black or white and highlights them
  with a contrasting border and Reduced Motion decreases the intensity of some effects and
  disables any elastic properties for the material". These "are available automatically whenever
  you use the new material".
- HIG Materials: variant appearance "can differ in response to certain system settings, like if
  people choose a preferred look for Liquid Glass in their device's settings, or turn on
  accessibility settings that reduce transparency or increase contrast".
- The "preferred look" is a Clear / Tinted choice under Settings › Display & Brightness ›
  Liquid Glass, added in iOS 26.1. Apple's setting text reads "Tinted increases opacity and adds
  more contrast" **[secondary]** ([TechCrunch](https://techcrunch.com/2025/10/20/apple-will-let-users-roll-back-the-liquid-glass-look-with-new-tinted-option)).
  The Flutter port describes it as an iOS 27 "slider, from Clear (0) to Tinted (1)" that raises the
  wash opacity, the border strength and the blur radius (4.5 → 18.7 pt at toolbar size)
  ([liquid_glass_renderer README](https://github.com/whynotmake-it/flutter_liquid_glass/tree/main/packages/liquid_glass_renderer)).
  That is the port's fit to Apple's output, not an Apple spec.
- Legibility: "Elements using Liquid Glass require clear separation from content to maintain
  legibility … controls sit on top of a system material, not directly on content" (WWDC25 356).
  Clear glass "needs a dimming layer … Without it, legibility gets noticeably worse" (219).

For Wheelhouse, the mapping is direct:

| Apple setting | Wheelhouse behaviour |
|---|---|
| Reduce transparency | `liquid`/`blur` → `tint` with higher alpha |
| Increase contrast | opaque fill and a contrasting 1 px border; drop refraction |
| Reduce motion | freeze any moving highlight; no elastic or morph animation |

The existing `animations` setting (`native/src/uishell/uishell_meta.h:33`) is the natural reduce
motion hook.

## 3. Open-source implementations (source read)

| Project | Platform | Licence | What the shader does |
|---|---|---|---|
| [Kyant0/AndroidLiquidGlass](https://github.com/Kyant0/AndroidLiquidGlass) ("Backdrop", branch `kmp`) | Compose, AGSL / Skiko | Apache-2.0 | rounded-rect SDF; analytic SDF gradient; circular height profile; **1 backdrop fetch** per pixel (7 with dispersion); separate highlight shader; blur via platform `BlurEffect`; vibrancy = saturation 1.5 colour matrix |
| [whynotmake-it/flutter_liquid_glass](https://github.com/whynotmake-it/flutter_liquid_glass) (`liquid_glass_renderer`) | Flutter, Impeller + Flutter GPU | Apache-2.0 | geometry pass renders a low-res RGBA16F "matte" (edge distance + surface direction); final pass refracts, frosts, tints, glints and adds a border; up to 16 superellipse shapes per layer with blending; `FakeGlass` fallback without refraction |
| [iyinchao/liquid-glass-studio](https://github.com/iyinchao/liquid-glass-studio) | WebGL2 / WebGPU | MIT | separate H/V Gaussian passes to `u_blurredBg`; Snell's-law edge factor; SDF normal by central differences; Fresnel mix to white; per-channel dispersion (3–6 fetches); `smin` merge of two shapes; continuous-corner ("squircle") rounded-rect SDF |
| [OverShifted/LiquidGlass](https://github.com/OverShifted/LiquidGlass) | C++ / OpenGL | MIT | superellipse SDF refraction plus small fixed Gaussian, noise and glow (`assets/shaders/BatchRenderer2D.glsl`) |
| [kube.io: Liquid Glass in CSS and SVG](https://kube.io/blog/liquid-glass-css-svg/) | CSS `backdrop-filter: url(#svg)` | article | precomputed displacement map (Snell's law over a convex-squircle bezel profile) fed to `feDisplacementMap`; rim highlight as a separate `feImage`; "Only Chrome currently supports using SVG filters as `backdrop-filter`" |

### The common technique
1. **Shape SDF.** Either a rounded rect (Kyant `sdRoundedRect`: `length(max(q,0)) - r +
   min(max(q.x,q.y),0)`) or a superellipse / continuous-corner rect (studio
   `continuousRoundedRectSDF`, OverShifted `sdSuperellipse`). Wheelhouse already has
   `rect_sdf` in `native/src/shaders/common.slang:4`.
2. **Bezel profile and normal.** Only a band of width *h* inside the edge refracts; the flat
   interior passes the backdrop through unchanged. Kyant:
   `d = circleMap(1 - (-sd)/refractionHeight) * refractionAmount`, with
   `circleMap(x) = 1 - sqrt(1 - x²)`, along the analytic SDF gradient. The studio uses Snell's law,
   `θt = asin(sin θi / n)` and `edgeFactor = -tan(θt - θi)`, with a numerical gradient. kube.io
   bakes the same profile into a displacement texture.
3. **Refraction.** Sample the (blurred) backdrop at `uv + d * normal`. A convex profile pulls rays
   inward, so samples stay near the shape. kube.io: "convex surfaces keep them inside". The sign
   chooses magnify (inward) or minify. Kyant passes `-refractionAmount`.
4. **Chromatic aberration (optional).** Sample R/G/B at slightly different offsets: 3 fetches in
   the studio, a 7-tap spectral spread in Kyant. Flutter found sub-quarter-pixel CA invisible and
   skips it below that threshold (`liquid_glass_final_render_core.glsl`, comments near line 104).
5. **Blur ("frost").** Blur happens *before* refraction, on the backdrop texture. Every
   implementation reuses an ordinary blur: the studio's separable Gaussian passes, Android's
   `RenderEffect` blur, Flutter's `BackdropFilter`.
6. **Rim, Fresnel and specular.** A highlight that depends on edge distance and on
   `dot(normal, lightDir)`: Kyant `pow(abs(dot(grad, lightDir)), falloff)`; studio
   `mix(color, white, fresnel)`, with fresnel a `pow(…, 5)` of edge distance. Flutter adds a dark
   outer contour and a glint along the light axis.
7. **Tint and adaptivity.** A tint mix after refraction. Flutter models Apple's brightness-mapped
   tint with per-model tone curves against backdrop luminance (`parametricTintTone`). The light/dark
   flip needs the backdrop's average luminance under the pill, which a heavily downsampled blur
   provides almost for free.
8. **Merging.** Polynomial smooth-min of the shapes' SDFs (studio `smin`:
   `mix(b,a,h) - k*h*(1-h)`). Flutter limits a blend group to 16 shapes and warns that animating
   blend-group geometry every frame is expensive.

## 4. Cost

### Separable Gaussian, Kawase, dual filter
- Bjørge, *Bandwidth-Efficient Rendering*, SIGGRAPH 2015 ([slides](https://community.arm.com/cfs-file/__key/communityserver-blogs-components-weblogfiles/00-00-00-20-66/siggraph2015_2D00_mmg_2D00_marius_2D00_slides.pdf),
  [notes](https://community.arm.com/cfs-file/__key/communityserver-blogs-components-weblogfiles/00-00-00-20-66/siggraph2015_2D00_mmg_2D00_marius_2D00_notes.pdf)):
  - Separable Gaussian with bilinear tap folding reduces "the number of required samples from 9 to
    5" for a 9-tap kernel. This is the technique Wheelhouse's `r_core_blur_uniforms` uses (Bjørge's
    ref. 2, [rastergrid](https://www.rastergrid.com/blog/2010/09/efficient-gaussian-blur-with-linear-sampling/)).
  - Kawase: "multiple passes, preferably at reduced resolution, by sampling four corners at
    increasing distance … ping-ponging between two equally sized textures". It originates in
    Kawase's GDC 2003 talk *Frame Buffer Postprocessing Effects in DOUBLE-S.T.E.A.L*. I did not
    find a primary copy of that talk.
  - Dual filter: "where Kawase ping-pongs between two equally sized textures, this new filter does
    downsampling and upsampling". The downsample pass takes 5 taps (centre ×4 plus 4 diagonal
    corners, /8). The upsample pass takes 8 taps.
  - For a 97×97 blur on a Mali-T760 MP8, I read the chart as 41.9 / 19.2 ms for Gaussian
    (1080p / 720p), 21.4 / 9.9 for box, 23.5 / 7.0 for 5×5 Gaussian, 4.5 / 2.8 for Kawase and
    2.8 / 1.7 for dual. "The dual filter only needs 7% of the total bandwidth compared to the
    linear sampling filter, and less than half compared to the kawase filter."
- KWin implements exactly this: `downsample.frag` takes 5 taps and `upsample.frag` takes 8. One to
  four iterations, each halving resolution (`blurOffsets` table, `src/plugins/blur/blur.cpp`
  ≈ lines 222–244). It "Fetch[es] the pixels behind the shape" by blitting the dirty rect of the
  render target into `framebuffers[0]` (≈ line 663)
  ([KWin blur.cpp](https://invent.kde.org/plasma/kwin/-/blob/master/src/plugins/blur/blur.cpp),
  [downsample.frag](https://invent.kde.org/plasma/kwin/-/blob/master/src/plugins/blur/shaders/downsample.frag),
  [upsample.frag](https://invent.kde.org/plasma/kwin/-/blob/master/src/plugins/blur/shaders/upsample.frag)).

Reads per output pixel:

| Method | Passes | Reads per pixel | Notes |
|---|---|---|---|
| Separable Gaussian, folded taps (Wheelhouse today) | 2, full res | 1 + 2·(`blur_count` − 1) bilinear reads per pass: 25 per pass, 50 total, for a 24-texel kernel | cost grows linearly with radius; capped at 32 kernel slots (`R_CoreBlurUniforms.kernel[32]`), i.e. a 63-texel kernel |
| Dual Kawase, k = 2 | 4 (2 down, 2 up) | 5 per downsample texel and 8 per upsample texel; per full-res output pixel 5·(¼+¹⁄₁₆) + 8·(¼+1) ≈ 12 | cost grows only slowly with radius (add a level per doubling); more render-target switches, which hurts tiny regions |
| Liquid lens on a pre-blurred texture | +0 or +1 | 1 (no CA), 3 (RGB CA), 7 (Kyant spectral) | plus SDF ALU, which Flutter measured as noise |

### What the copy costs in Wheelhouse
- **Engines that render to the default framebuffer have to copy it.** Impeller copies "the whole
  render pass behind it, usually the entire screen" for each `BackdropFilter`
  (liquid_glass_renderer README, "Glass on glass"). KWin blits the dirty region.
- **Wheelhouse draws everything into `stage_target`,** a window-sized `GL_RGBA16F` FBO
  (`render_opengl.c` ≈ line 1013), and blits it to the window once at the end (≈ line 1070). The
  backdrop is therefore already a texture. The only rule is the usual one: a pass cannot sample
  the stage while writing it. That is why `r_ogl_blur` goes stage → `stage_scratch_target` (H pass)
  → stage (V pass). The H pass covers the rect widened vertically by the kernel radius plus one
  texel; the V pass is masked to the rounded rect (`r_core_blur_pass`, `render_core.c` ≈ line
  258).
- **Example pill [estimate].** 224×80 px, `blur_size` 24 texels → `blur_count` 13 → 25 bilinear
  reads per fragment.
  - H pass: (224+2)×(80+2·25) ≈ 29.4 k fragments × 25 ≈ 0.73 M reads.
  - V pass: 17.9 k × 25 ≈ 0.45 M reads.
  - Total ≈ 1.2 M fetches of RGBA16F and 2 draws.
  - For scale, one full-window fill of a 2560×1600 stage is 4.1 M fragments. The pill's blur costs
    about a quarter of one window fill in fetches, regardless of what the rest of the frame does.
  - A dual-Kawase version would read fewer texels (≈ 12 per pixel at k = 2) but needs 4–8 tiny
    draws. At this size and radius the separable kernel is fine; Kawase wins for large regions or
    big radii.
- **The refraction is nearly free on top.** Blur is translation-invariant, so "refract, then
  blur" equals reading the H-blurred scratch at the refracted coordinate in the V pass. A liquid
  pass can therefore *replace* the V pass: for each pill fragment, compute `offset = lens(sdf)`,
  then run the vertical kernel on scratch at `uv + offset`. Widen the H pass by the maximum
  refraction offset. The cost stays 2 passes, plus ALU and the wider H margin. CA tripled across
  all V taps would triple the V pass. Apply CA only to the outermost bevel pixels, or skip it, as
  Flutter does below a quarter pixel.

### Measured numbers others publish
- Flutter (Pixel 10, Impeller/Vulkan, 120 Hz), per element on the GPU rail: readback ≈ 115 mW, plain
  blur σ7 ≈ 165 mW, FakeGlass ≈ 230 mW, real glass ≈ 335 mW. "σ≤4 disables Impeller's downsample
  and costs more than σ7; σ20 costs ~3× σ7." In a real app scroll, GPU draw was 88 mW with glass
  off, 224 mW fake and 247 mW real, while CPU was ≈ 1.34 W in every state. On an iPhone 15 (A16),
  real glass cost about 2 ms more GPU per 60 Hz frame than fake glass
  ([performance audit](https://github.com/whynotmake-it/flutter_liquid_glass/blob/main/packages/liquid_glass_renderer/example/tool/results/performance-audit.md),
  entries 2026-09-13 and 2026-09-14).
- Apple publishes no numbers. It says to limit concurrent effects and to group them in containers
  (section 1).

## 5. Low-end and software GL

- **llvmpipe.** "a software rasterizer that uses LLVM to do runtime code generation … multithreaded
  … (up to 32 [cores])". The page gives no texture-sampling figures
  ([Mesa llvmpipe docs](https://docs.mesa3d.org/drivers/llvmpipe.html)). Every bilinear fetch is CPU
  work, so the ≈1.2 M-fetch pill blur is real per-frame CPU time there. I found no published
  measurement; measure it in our CI image. CI runs UI diagnostics with `LIBGL_ALWAYS_SOFTWARE=1`
  (`.github/workflows/build.yml` ≈ lines 162, 186, 197).
- **KWin** turns blur off by default when `context->isSoftwareRenderer()`, on Intel before Sandy
  Bridge, and on Panfrost ≤ Mali T8xx. It also turns it off on Lima and VideoCore because "The blur
  effect works, but is painfully slow (FPS < 5)" (`BlurEffect::enabledByDefault`, blur.cpp
  ≈ lines 427–446). `supported()` requires OpenGL compositing.
- **GNOME.** gnome-shell's `ShellBlurEffect` began in 2020 as "a moderately fast gaussian blur" for
  the lock screen and was later rebuilt on `ClutterBlurNode`
  ([commit list](https://mail.gnome.org/archives/commits-list/2020-January/msg03439.html),
  [ClutterBlurNode commit](https://lists.gnome.org/archives/commits-list/2020-December/msg04758.html)).
  For client windows, the staging Wayland protocol `ext-background-effect-v1` lets a client set a
  blur *region* only: "The blur algorithm is subject to compositor policies". Support is listed for
  Mutter 51, KWin 6.7, COSMIC, Hyprland and niri ([wayland.app](https://wayland.app/protocols/ext-background-effect-v1)).
  This is relevant to Wheelhouse's popups. `wm_window_popup_blur` is still an empty stub in both
  Linux window managers (`native/src/linux/window_manager/linux_window_manager.c:1151`,
  `wayland/linux_wayland_window_manager.c:1397`).
- **Windows.** Acrylic's recipe is "background, blur, exclusion blend, color/tint overlay, noise".
  "Rendering acrylic surfaces is GPU-intensive … Acrylic effects are automatically disabled when a
  device enters Battery Saver mode". Both kinds of acrylic "appear as a solid color" when
  transparency effects are off, in Battery Saver, and "When the app runs on low-end hardware".
  Background acrylic also goes solid when the window deactivates and on Xbox or in tablet mode
  ([Acrylic](https://learn.microsoft.com/en-us/windows/apps/design/style/acrylic)). Mica is "designed
  for performance as [it captures] the background wallpaper only once" and has the same solid-colour
  fallbacks ([Mica](https://learn.microsoft.com/en-us/windows/apps/design/style/mica)).
  `AcrylicBrush.AlwaysUseFallback` forces the solid colour
  ([API](https://learn.microsoft.com/en-us/uwp/API/windows.ui.xaml.media.acrylicbrush.alwaysusefallback?view=winrt-22621)).
- **Android.** Kyant's library silently drops effects it can't run: `lens()` returns early without
  AGSL (API 33+), and `blur()` returns early without `RenderEffect` (API 31+) (`effects/Lens.kt`,
  `effects/Blur.kt`).

## 6. Cheap fallbacks and how others fall back

- **Solid or tinted with no backdrop read.** This is Microsoft's universal fallback, Apple's
  Reduce Transparency direction ("frostier", more opaque) and Flutter's advice: "For low power,
  don't sample the backdrop. `FakeGlass` pays the same copy and blur as full glass … draw an opaque
  surface instead" (README, Performance).
- **Tint with rim and shadow.** Still reads as glass at pill size. All three cues are things
  Wheelhouse's rect shader already draws: a translucent fill, a 1 px inner highlight on the
  light-facing edge (or a gradient border) and a soft drop shadow (`UI_BoxFlag_DrawDropShadow`).
  Costs nothing beyond rect instances.
- **Blur without refraction.** Flutter's `FakeGlass` keeps "frost, tint, the color model, the glint,
  the border" and only drops the rim bending (README, FakeGlass). Visually it is close, and in
  Wheelhouse it costs almost the same as `liquid` (section 4). So once blur is on, refraction is not
  the expensive part.
- **Cached blur.** Mica captures once. For Wheelhouse, Views already render into cached surfaces
  whose content hash says when they changed (`dr_surface_end_cached` → `preserve`,
  `native/src/draw/draw.c` ≈ lines 885–900). A pill over a View could keep its blurred backdrop in a
  small texture and re-blur only when the View's surface re-rendered or the pill moved. A static
  View then costs one texture draw per frame for the pill.
- **Downsampled blur.** Blurring at ½ or ¼ resolution (one Kawase down step) cuts fetches by 4–16×.
  It suits llvmpipe if `blur` is ever wanted there.

---

## Sketch: minimal liquid-glass fragment shader (one rounded-rect pill)

Pseudocode, not production code. It assumes a pre-blurred backdrop texture `blurred`; this is the
3-pass form, and the 2-pass form is described below. Coordinates are in pixels relative to the
pill's centre.

```glsl
// uniforms
//   half_size   : pill half extents (px)
//   radius      : corner radius (px); radius = half_size.y for a capsule
//   bezel       : width of the refracting band inside the edge (px), ~0.3*radius
//   strength    : max refraction offset (px); negative magnifies toward the centre
//   light_dir   : normalized 2D light direction (theme constant, or tilt-driven)
//   tint        : premultiplied rgba, alpha ~0.1–0.3 (regular) / ~0 (clear)
//   rim_color   : highlight colour (white at low alpha)
//   px_to_uv    : 1 / backdrop size; origin_uv: backdrop uv of pill centre

float sd_round_rect(vec2 p, vec2 b, float r) {          // == rect_sdf in common.slang
    vec2 q = abs(p) - (b - r);
    return length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - r;
}

vec2 sd_grad(vec2 p, vec2 b, float r) {                 // analytic outward normal
    vec2 q = abs(p) - (b - r);
    vec2 g = (q.x > 0.0 || q.y > 0.0) ? normalize(max(q, 0.0))
                                      : (q.x > q.y ? vec2(1, 0) : vec2(0, 1));
    return sign(p) * g;
}

vec4 shade(vec2 p /* px from centre */) {
    float sd = sd_round_rect(p, half_size, radius);
    float coverage = clamp(0.5 - sd, 0.0, 1.0);         // 1 px AA edge
    if (coverage <= 0.0) discard;

    // 1. lens: only inside the bezel band; circular profile like Kyant's circleMap
    float t = clamp(1.0 + sd / bezel, 0.0, 1.0);        // 0 in the flat middle, 1 at the edge
    float bend = 1.0 - sqrt(1.0 - t * t);
    vec2  n = sd_grad(p, half_size, radius);
    vec2  offset_px = n * bend * strength;

    // 2. sample the frosted backdrop at the refracted spot (1 fetch; 3 for RGB CA)
    vec3 col = texture(blurred, origin_uv + (p + offset_px) * px_to_uv).rgb;

    // 3. tint (Apple maps tint to backdrop brightness; a plain mix is the floor)
    col = mix(col, tint.rgb, tint.a);

    // 4. rim / Fresnel-ish highlight: strongest at the edge facing the light
    float edge = smoothstep(-1.5, 0.0, sd);             // ~1.5 px band
    float facing = pow(abs(dot(n, light_dir)), 2.0);
    col += rim_color.rgb * rim_color.a * edge * facing;
    col += rim_color.rgb * 0.15 * t * t;                // soft inner glow along the bezel

    return vec4(col, 1.0) * coverage;                   // premultiplied
}
```

2-pass variant for Wheelhouse: drop the separate `blurred` texture. Let `shade` run in place of the
existing vertical blur pass and replace step 2 with the vertical kernel loop over
`stage_scratch_target` at `uv + offset_px * px_to_uv`. The H pass needs its rect widened by
`|strength|`. Light/dark adaptivity can come from one extra fetch of a heavily downsampled backdrop
at the pill centre, or from the mean of the kernel taps already read.

---

## Open questions for Wheelhouse

1. **Where is the pill drawn relative to the View's surface?** The in-window blur is skipped inside
   surface brackets: "a blur pass would sever the surface's UI pass & its result would composite
   under, not into, the surface" (`native/src/shell/shell_core.c` ≈ lines 10833–10840). Views that
   render through `UI_BoxFlag_RenderToSurface` (≈ line 10844) therefore cannot blur a pill drawn
   inside their bracket. There are two options:
   - Draw the pill after the surface composites, on the stage. This works with today's blur, but the
     pill re-blurs every frame.
   - Make the View's surface texture the backdrop. It is already "the View's content under the
     pill", needs no copy, and allows a cached blur keyed on the surface's `rendered_hash`. This
     needs a blur/glass pass whose source is a surface texture rather than the stage.
     `R_PassParams_Effect` already models texture → texture links but is full-surface, not
     region-masked.
2. **Pass shape.** Should `liquid` be a new `R_PassKind_Glass` that carries the blur params plus
   lens params, or a flag on `R_PassParams_Blur`? The latter keeps one H/V implementation in all
   three backends (GL `r_ogl_blur`, D3D11 `render_d3d11.c` ≈ line 1681, Metal `render_metal.c`
   ≈ line 711). The shader is Slang compiled to GLSL/HLSL/MSL (`native/src/shaders/generated/`), so
   one `glass.slang` covers every backend.
3. **Settings shape.** Today there are three booleans: `background_blur` (default on),
   `opaque_backgrounds` and `drop_shadows` (`native/src/uishell/uishell_meta.h:50–54`;
   `shell_core.c:10681`). Should the material mode be one enum setting, `glass: off | tint | blur |
   liquid`, that subsumes `background_blur`, with a per-theme default and the user setting as a
   cap? The theme sets the look; the user and the renderer cap it.
4. **Renderer capability detection.** Nothing queries `GL_RENDERER` today. Add a check at
   `r_init` (llvmpipe / softpipe / swrast) so the default becomes `tint` on software GL, as KWin
   does. Should the CI image pin `glass` explicitly so goldens stay stable?
5. **Readback and goldens.** `r_pass_list_readback` reproduces the blur with an RGBA8 stage and
   scratch (`render_opengl.c` ≈ lines 1385–1440), while the window path uses RGBA16F. Refraction
   magnifies banding and edge differences, so goldens may need the half-float path or a tolerance.
6. **Light source.** Apple moves highlights with device motion. Desktop has no tilt. Use a fixed
   theme light direction, optionally nudged by pointer position for `interactive` pills, and frozen
   under `animations = 0`.
7. **Merging.** Do we want pill-to-pill morphing (smooth-min), for example when the overflow button
   expands into a menu? That multiplies SDF work per fragment and needs both shapes in one pass, as
   Apple's container does. Defer until a design needs it.
8. **Linux popups.** Glass popups need compositor blur behind the window. `wm_window_popup_blur` is
   empty on X11 and Wayland. `ext-background-effect-v1` (KWin 6.7, Mutter 51) is the portable
   route, but the compositor picks the algorithm, so lensing is impossible there; only blur plus
   in-window rim and tint.
9. **Software renderer someday.** A CPU renderer would want `tint` only, or a cached downsampled
   blur recomputed when the View's surface changes, never per frame.
