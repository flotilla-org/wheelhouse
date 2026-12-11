"""PROTOTYPE (#910): a numpy model of the glass pill shader, for fitting
against Apple's Liquid Glass renders. Mirrors native/src/shaders/blur.slang:
separable Gaussian, lens offset in the vertical pass, rim, then a tint fill
drawn over the result. Works at 1x: images are downsampled from 2x refs.

  python3 model.py render <backdrop.png> <out.png> [param=value ...]
  python3 model.py fit <ref_dir> <variant> [iterations]   # e.g. regular__dark
  (ref_dir holds Apple's renders; scroll__<variant>__<offset>.png frames join the fit)
"""
import json, sys, glob, os
import numpy as np
from PIL import Image

W, H = 1200, 600
PILL = (W/2 - 160, H/2 - 32, W/2 + 160, H/2 + 32)  # x0 y0 x1 y1, points

DEFAULTS = dict(
    blur=6.5,         # Gaussian sigma, points (blur_size 14 in the GL kernel)
    lens=29.0,        # how far the edge band pulls the backdrop inwards, points
    bezel=32.0,       # width of that band
    profile=2.0,      # 2 = circle map; higher sharpens the bend towards the edge
    rim=0.5,          # rim highlight strength
    rim_width=2.5,    # rim band, points
    glow=0.08,        # inner glow along the bezel
    light=-2.2,       # light angle, radians (screen space, y down); -2.2 = top left
    tint_r=0.12, tint_g=0.12, tint_b=0.12, tint_a=0.14,
    # Adaptive tint: alpha and grey level move with the backdrop's mean
    # luminance under the pill (Apple tints harder over bright content).
    tint_a_lum=0.0,   # added to tint_a per unit of mean luminance
    tint_grey_lum=0.0,  # added to the tint's grey level per unit of mean luminance
    gain=1.0,         # brightness gain on the refracted backdrop (clear brightens)
    sat=1.0,          # saturation on the refracted backdrop
    frost_lum=0.0,    # extra blur sigma per unit of mean luminance (clear frosts over bright content)
    shadow=0.0,       # halo strength: > 0 darkens, < 0 lightens towards white
    shadow_r=12.0,    # halo blur sigma, points
    shadow_dy=4.0,    # halo offset down, points
)
# Negative lens pulls from outside the shape, as Apple's edge does.

def load(path):
    im = Image.open(path).convert('RGB')
    if im.size != (W, H):
        im = im.resize((W, H), Image.BOX)
    return np.asarray(im, dtype=np.float32) / 255.0

def gauss_blur(img, sigma):
    if sigma < 0.3:
        return img
    r = int(np.ceil(sigma * 3))
    x = np.arange(-r, r + 1, dtype=np.float32)
    k = np.exp(-x * x / (2 * sigma * sigma)); k /= k.sum()
    pad = np.pad(img, ((0, 0), (r, r), (0, 0)), mode='edge')
    h = sum(k[i] * pad[:, i:i + img.shape[1]] for i in range(2 * r + 1))
    pad = np.pad(h, ((r, r), (0, 0), (0, 0)), mode='edge')
    return sum(k[i] * pad[i:i + img.shape[0]] for i in range(2 * r + 1))

def sample(img, x, y):
    x = np.clip(x, 0, img.shape[1] - 1.001); y = np.clip(y, 0, img.shape[0] - 1.001)
    x0 = np.floor(x).astype(int); y0 = np.floor(y).astype(int)
    fx = (x - x0)[..., None]; fy = (y - y0)[..., None]
    a = img[y0, x0]; b = img[y0, x0 + 1]; c = img[y0 + 1, x0]; d = img[y0 + 1, x0 + 1]
    return (a * (1 - fx) + b * fx) * (1 - fy) + (c * (1 - fx) + d * fx) * fy

def render(bg, p, pill=PILL):
    p = {**DEFAULTS, **p}
    H, W = bg.shape[:2]
    out = bg.copy()
    x0, y0, x1, y1 = pill
    cx, cy = (x0 + x1) / 2, (y0 + y1) / 2
    hw, hh = (x1 - x0) / 2, (y1 - y0) / 2
    radius = hh
    ys, xs = np.mgrid[0:H, 0:W].astype(np.float32) + 0.5
    px, py = xs - cx, ys - cy
    qx, qy = np.abs(px) - hw + radius, np.abs(py) - hh + radius
    sd = np.hypot(np.maximum(qx, 0), np.maximum(qy, 0)) + np.minimum(np.maximum(qx, qy), 0) - radius
    cov = np.clip(0.5 - sd, 0, 1)
    if p['shadow'] != 0:
        sh = gauss_blur(cov[..., None], max(p['shadow_r'], 0.5))[..., 0]
        sh = np.roll(sh, int(round(p['shadow_dy'])), axis=0)[..., None]
        if p['shadow'] > 0: out = out * (1 - p['shadow'] * sh)
        else: out = out + (-p['shadow']) * sh * (1 - out)
    inside = cov > 0
    lum0 = float((gauss_blur(bg, p['blur'])[inside] @ np.array([0.2126, 0.7152, 0.0722], dtype=np.float32)).mean())
    blurred = gauss_blur(bg, p['blur'] + max(p['frost_lum'], 0) * lum0)
    t = np.clip(1 + sd / max(p['bezel'], 1), 0, 1)
    bend = 1 - (1 - t ** p['profile']) ** (1 / p['profile'])
    gx = np.where((qx > 0) | (qy > 0), np.maximum(qx, 0), (qx > qy).astype(np.float32))
    gy = np.where((qx > 0) | (qy > 0), np.maximum(qy, 0), (qx <= qy).astype(np.float32))
    gl = np.hypot(gx, gy) + 1e-6
    nx, ny = np.sign(px) * gx / gl, np.sign(py) * gy / gl
    sx = xs - nx * bend * p['lens'] - 0.5
    sy = ys - ny * bend * p['lens'] - 0.5
    col = sample(blurred, sx, sy)
    grey = (col @ np.array([0.2126, 0.7152, 0.0722], dtype=np.float32))[..., None]
    col = (grey + (col - grey) * p['sat']) * p['gain']
    lx, ly = np.cos(p['light']), np.sin(p['light'])
    facing = (nx * lx + ny * ly) ** 2
    edge = np.clip((sd + p['rim_width']) / p['rim_width'], 0, 1)
    edge = edge * edge * (3 - 2 * edge)
    rim = p['rim'] * edge * facing + p['glow'] * t * t
    col = col + rim[..., None]
    lum = float((blurred[inside] @ np.array([0.2126, 0.7152, 0.0722], dtype=np.float32)).mean())
    a = np.clip(p['tint_a'] + p['tint_a_lum'] * lum, 0, 1)
    tint = np.clip(np.array([p['tint_r'], p['tint_g'], p['tint_b']], dtype=np.float32) + p['tint_grey_lum'] * lum, 0, 1)
    col = col * (1 - a) + tint * a
    m = cov[..., None]
    out = np.where(inside[..., None], out * (1 - m) + np.clip(col, 0, 1) * m, out)
    return np.clip(out, 0, 1)

def save(img, path):
    Image.fromarray((img * 255 + 0.5).astype(np.uint8)).save(path)

# Fitting works on a window around the pill: the halo reaches ~38 pt out,
# and the lens and blur read up to ~60 pt beyond that.
MARGIN, PAD = 40, 100
def window(img):
    x0, y0, x1, y1 = (int(v) for v in PILL)
    return img[y0 - MARGIN - PAD:y1 + MARGIN + PAD, x0 - MARGIN - PAD:x1 + MARGIN + PAD]
WPILL = (MARGIN + PAD, MARGIN + PAD, MARGIN + PAD + PILL[2] - PILL[0], MARGIN + PAD + PILL[3] - PILL[1])

BOUNDS = dict(blur=(0, 20), lens=(-80, 80), bezel=(2, 32), profile=(1, 6), rim=(-1, 1), rim_width=(0.5, 6),
              glow=(-0.5, 0.5), light=(-3.15, 3.15), tint_r=(0, 1), tint_g=(0, 1), tint_b=(0, 1), tint_a=(0, 1),
              tint_a_lum=(-1, 1), tint_grey_lum=(-1, 1), gain=(0.5, 2), sat=(0, 3), frost_lum=(0, 20), shadow=(-1, 1), shadow_r=(1, 30), shadow_dy=(-10, 10))
def clamp(params):
    return {k: min(max(v, BOUNDS[k][0]), BOUNDS[k][1]) if k in BOUNDS else v for k, v in params.items()}

def loss(params, pairs):
    return float(np.mean([np.abs(render(bg, params, WPILL)[PAD:-PAD, PAD:-PAD] - ref[PAD:-PAD, PAD:-PAD]).mean() for bg, ref in pairs]))

def fit(ref_dir, variant, iters=200):
    pairs = []
    for ref in sorted(glob.glob(os.path.join(ref_dir, f'*__{variant}.png'))):
        name = os.path.basename(ref).split('__')[0]
        bg = load(os.path.join(ref_dir, f'{name}__none.png'))
        pairs.append((window(bg), window(load(ref))))
    # Scroll storyboard frames pair with the tall backdrop cut at their offset.
    tall_path = os.path.join(os.path.dirname(ref_dir.rstrip('/')), 'backdrop_scroll_tall.png')
    if os.path.exists(tall_path):
        tall = Image.open(tall_path).convert('RGB')
        tall = np.asarray(tall.resize((W, tall.height * W // tall.width), Image.BOX), dtype=np.float32) / 255.0
        for ref in sorted(glob.glob(os.path.join(ref_dir, f'scroll__{variant}__*.png'))):
            off = int(os.path.basename(ref).rsplit('__', 1)[1].split('.')[0])
            pairs.append((window(tall[off:off + H]), window(load(ref))))
    print(len(pairs), 'pairs')
    keys = [k for k in DEFAULTS]
    if os.environ.get('NM'):
        lo = np.array([BOUNDS[k][0] for k in keys]); hi = np.array([BOUNDS[k][1] for k in keys])
        def f(x):
            return loss(clamp({k: float(lo[i] + x[i] * (hi[i] - lo[i])) for i, k in enumerate(keys)}), pairs)
        x0 = np.array([(min(max(DEFAULTS[k] if k not in json.load(open(os.environ['SEED'])) else json.load(open(os.environ['SEED']))[k], lo[i]), hi[i]) - lo[i]) / (hi[i] - lo[i]) for i, k in enumerate(keys)]) if os.environ.get('SEED') else np.array([(DEFAULTS[k] - lo[i]) / (hi[i] - lo[i]) for i, k in enumerate(keys)])
        n = len(keys); simplex = [x0] + [x0 + np.eye(n)[i] * 0.08 for i in range(n)]
        vals = [f(s) for s in simplex]
        for it in range(int(os.environ.get('NM'))):
            order = np.argsort(vals); simplex = [simplex[i] for i in order]; vals = [vals[i] for i in order]
            c = np.mean(simplex[:-1], axis=0); xr = c + (c - simplex[-1]); fr = f(xr)
            if fr < vals[0]:
                xe = c + 2 * (c - simplex[-1]); fe = f(xe)
                simplex[-1], vals[-1] = (xe, fe) if fe < fr else (xr, fr)
            elif fr < vals[-2]:
                simplex[-1], vals[-1] = xr, fr
            else:
                xc = c + 0.5 * (simplex[-1] - c); fc = f(xc)
                if fc < vals[-1]: simplex[-1], vals[-1] = xc, fc
                else:
                    simplex = [simplex[0]] + [simplex[0] + 0.5 * (s - simplex[0]) for s in simplex[1:]]
                    vals = [vals[0]] + [f(s) for s in simplex[1:]]
            if it % 20 == 0: print('nm', it, round(min(vals), 5), flush=True)
        b = simplex[int(np.argmin(vals))]
        DEFAULTS.update(clamp({k: float(lo[i] + b[i] * (hi[i] - lo[i])) for i, k in enumerate(keys)}))
        os.environ.pop('SEED')
    step = {k: max(abs(v) * 0.25, 0.05) for k, v in DEFAULTS.items()}
    seed = os.environ.get('SEED')
    best = clamp({**DEFAULTS, **(json.load(open(seed)) if seed else {})}); best_l = loss(best, pairs)
    for k, v in (('lens', -29.0), ('shadow', -0.3)):
        trial = dict(best); trial[k] = v
        l = loss(trial, pairs)
        if l < best_l: best, best_l = trial, l
    print('start', round(best_l, 5))
    for it in range(iters):
        improved = False
        for k in keys:
            for sgn in (1, -1):
                trial = dict(best); trial[k] = best[k] + sgn * step[k]
                trial = clamp(trial)
                if trial[k] == best[k]: continue
                l = loss(trial, pairs)
                if l < best_l:
                    best, best_l, improved = trial, l, True
                    break
        if not improved:
            for k in keys: step[k] *= 0.5
            if max(step.values()) < 1e-3: break
        print(it, round(best_l, 5), flush=True)
    json.dump(best, open(f'fit_{variant}.json', 'w'), indent=1)
    print(json.dumps(best, indent=1))

if __name__ == '__main__':
    if sys.argv[1] == 'render':
        params = {a.split('=')[0]: float(a.split('=')[1]) for a in sys.argv[4:]}
        save(render(load(sys.argv[2]), params), sys.argv[3])
    elif sys.argv[1] == 'fit':
        fit(sys.argv[2], sys.argv[3], int(sys.argv[4]) if len(sys.argv) > 4 else 200)
