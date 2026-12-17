"""LUNA artwork regions in the supplied 2000 × 1125 asset sheet."""
import math
import tkinter as tk
from pathlib import Path

from bench_nebula import nebula_backdrop, nebula_glass, nebula_sky, nebula_slice

try:
    from PIL import Image, ImageChops, ImageDraw, ImageOps, ImageTk
except ImportError:
    Image = None


REGIONS = {
    "hero": (85, 236, 718, 580),
    "desktop": (850, 260, 1151, 561),
    "results": (1282, 236, 1914, 580),
    "cover": (875, 675, 1126, 1019),
    "splash": (1397, 692, 1804, 902),
    "home": (121, 974, 136, 989),
    "builds": (166, 974, 181, 989),
    "results_icon": (190, 974, 205, 989),
    "settings": (143, 974, 158, 989),
}

MACABRE_SPRITES = {"home": (0, 435, 29, 28), "divider": (32, 435, 199, 38), "wax": (240, 435, 146, 161)}
MACABRE_SPRITES.update({name: (index * 87, 363, 87, 72) for index, name in enumerate((
    "processor", "graphics", "memory", "os", "builds", "link", "results_icon", "settings",
    "skull", "key", "terminal", "monitor"))})
MACABRE_MOTION = {"run": (0, 340, 111, 5), "candle": (111, 96, 124, 10), "sigil": (235, 126, 128, 10)}


def desktop_icon(sheet):
    icon = sheet.crop(REGIONS["desktop"]).convert("RGBA")
    mask = Image.new("L", icon.size)
    ImageDraw.Draw(mask).rounded_rectangle((1, 1, icon.width - 2, icon.height - 2), radius=64, fill=255)
    icon.putalpha(mask)
    return icon


class AssetSheet:
    def __init__(self, path):
        self.directory = Path(path).parent
        self.lunar_source = None
        self.macabre_source = None
        self._macabre_moulding = None
        self._macabre_finish = None
        self._macabre_controls = None
        self._macabre_photos = {}
        self._lunar_failed = False
        self._photo_cache = {}
        self._nebula_sky = None
        self._nebula_key = None
        self._nebula_scene = None
        if Image is None:
            self.source = tk.PhotoImage(file=path)
        else:
            with Image.open(path) as source:
                self.source = source.convert("RGBA")

    def photo(self, name, size, *, background=None, tint=None, recolor=False):
        key = (name, tuple(size), background, tint, recolor)
        if key not in self._photo_cache:
            if len(self._photo_cache) >= 64:
                self._photo_cache.pop(next(iter(self._photo_cache)))
            self._photo_cache[key] = self._make_photo(name, size, background=background, tint=tint, recolor=recolor)
        return self._photo_cache[key]

    def clear_cache(self):
        self._photo_cache.clear()
        self._macabre_photos.clear()
        self._nebula_key = self._nebula_scene = None

    def macabre_sprite(self, name, size, frame=0):
        if Image is None:
            return None
        key = name, size, frame
        if key in self._macabre_photos:
            return self._macabre_photos[key]
        if self._macabre_controls is None:
            try:
                with Image.open(self.directory / "macabre-controls.png") as atlas:
                    self._macabre_controls = atlas.convert("RGBA")
            except OSError:
                return None
        if name in MACABRE_MOTION:
            top, width, height, count = MACABRE_MOTION[name]
            left = (frame % count) * width
        else:
            left, top, width, height = MACABRE_SPRITES[name]
        sprite = self._macabre_controls.crop((left, top, left + width, top + height))
        if name != "run":
            red, green, blue, alpha = sprite.split()
            peaks = ImageChops.lighter(ImageChops.lighter(red, green), blue)
            mask = peaks.point(lambda value: max(0, min(255, (value - 33) * 255 // 48)))
            sprite.putalpha(ImageChops.multiply(alpha, mask))
        picture = ImageTk.PhotoImage(ImageOps.contain(sprite, size, Image.Resampling.LANCZOS))
        if len(self._macabre_photos) >= 72:
            self._macabre_photos.pop(next(iter(self._macabre_photos)))
        self._macabre_photos[key] = picture
        return picture

    def macabre_frame(self, size, background, *, corner_size=33, textured=True, lit=False):
        if Image is None:
            return None
        width, height = size
        corner_size = min(corner_size, width // 2, height // 2)
        if corner_size < 7:
            return None
        if self._macabre_moulding is None:
            with Image.open(self.directory / "macabre-brass-corner.png") as source:
                sprite = source.convert("RGBA")
            # Keep the curled elbow and sample the far end of its straight rail.
            elbow = sprite.crop((22, 26, 830, 834))
            rail = sprite.crop((870, 28, 1190, 152))
            self._macabre_moulding = elbow, rail
        elbow, rail = self._macabre_moulding
        surface = Image.new("RGBA", size, background if textured else (0, 0, 0, 0))
        if textured:
            if self._macabre_finish is None:
                with Image.open(self.directory / "crimson-macabre.png") as source:
                    grain = source.crop((30, 440, 615, 698)).convert("L")
                self._macabre_finish = ImageOps.autocontrast(grain, cutoff=3)
            grain = self._macabre_finish.resize(size, Image.Resampling.BILINEAR)
            r, g, b = (int(background[i:i + 2], 16) for i in (1, 3, 5))
            low = tuple(max(0, value - delta) for value, delta in zip((r, g, b), (7, 7, 6)))
            high = tuple(min(255, value + delta) for value, delta in
                         zip((r, g, b), (50, 19, 8) if lit else (14, 12, 9)))
            surface = ImageOps.colorize(grain, low, high, mid=(r, g, b), midpoint=145).convert("RGBA")
            if lit:
                light = ImageOps.invert(Image.radial_gradient("L")).resize(size, Image.Resampling.BILINEAR)
                ember = Image.new("RGBA", size, "#DD733A")
                ember.putalpha(light.point(lambda value: round(value * .40)))
                surface.alpha_composite(ember)
        thickness = max(2, round(corner_size * .15))
        if width > 2 * corner_size:
            edge = rail.resize((width - 2 * corner_size, thickness), Image.Resampling.LANCZOS)
            surface.alpha_composite(edge, (corner_size, 0))
            surface.alpha_composite(ImageOps.flip(edge), (corner_size, height - thickness))
        if height > 2 * corner_size:
            edge = rail.transpose(Image.Transpose.TRANSPOSE)
            edge = edge.resize((thickness, height - 2 * corner_size), Image.Resampling.LANCZOS)
            surface.alpha_composite(edge, (0, corner_size))
            surface.alpha_composite(ImageOps.mirror(edge), (width - thickness, corner_size))
        corner = elbow.resize((corner_size, corner_size), Image.Resampling.LANCZOS)
        surface.alpha_composite(corner, (0, 0))
        surface.alpha_composite(ImageOps.mirror(corner), (width - corner_size, 0))
        surface.alpha_composite(ImageOps.flip(corner), (0, height - corner_size))
        surface.alpha_composite(corner.rotate(180), (width - corner_size, height - corner_size))
        return ImageTk.PhotoImage(surface)

    def _load_lunar_source(self):
        if self.lunar_source is None and not self._lunar_failed:
            path = self.directory / "lunar-orbit.png"
            if Image is None:
                self.lunar_source = tk.PhotoImage(file=path)
            else:
                with Image.open(path) as source:
                    self.lunar_source = source.convert("RGB")
        if self.lunar_source is None:
            raise OSError("lunar-orbit.png unavailable")
        return self.lunar_source

    def prepare_nebula(self, size, hero_box, background, panel):
        if Image is None:
            return False
        key = size, hero_box, background, panel
        if self._nebula_key != key:
            try:
                if self._nebula_sky is None:
                    self._nebula_sky = nebula_sky(self._load_lunar_source(), (720, 560), background)
                scene = nebula_backdrop(self._nebula_sky, size, hero_box, background, fade_opacity)
                self._nebula_scene = scene, nebula_glass(scene, panel)
            except (OSError, ValueError):
                self._lunar_failed = self.lunar_source is None
                self._nebula_scene = None
            self._nebula_key = key
            for photo_key in list(self._photo_cache):
                if photo_key[0] == "nebula":
                    del self._photo_cache[photo_key]
        return self._nebula_scene is not None

    def nebula_photo(self, box, *, glass=False):
        key = "nebula", box, glass
        if key not in self._photo_cache:
            if len(self._photo_cache) >= 64:
                self._photo_cache.pop(next(iter(self._photo_cache)))
            raw_scene, tinted_scene = self._nebula_scene
            _, _, background, panel = self._nebula_key
            image = nebula_slice(tinted_scene if glass else raw_scene, box, panel if glass else background)
            self._photo_cache[key] = ImageTk.PhotoImage(image)
        return self._photo_cache[key]

    def nebula_color(self, x, y):
        glass = self._nebula_scene[1]
        point = x // 2, y // 2
        if 0 <= point[0] < glass.width and 0 <= point[1] < glass.height:
            return "#%02x%02x%02x" % glass.getpixel(point)
        return self._nebula_key[3]

    def _make_photo(self, name, size, *, background=None, tint=None, recolor=False):
        if name == "macabre_crest":
            if Image is None:
                return tk.PhotoImage(file=self.directory / "macabre-crest.png").subsample(8)
            with Image.open(self.directory / "macabre-crest.png") as source:
                picture = ImageOps.contain(source, size, Image.Resampling.LANCZOS)
            return ImageTk.PhotoImage(picture)
        if name == "crimson_macabre":
            if Image is None:
                return self.tk_photo("hero", size, background, tint, recolor)
            if self.macabre_source is None:
                with Image.open(self.directory / "crimson-macabre.png") as source:
                    self.macabre_source = source.convert("RGBA")
            photo = ImageOps.fit(self.macabre_source, size, method=Image.Resampling.LANCZOS,
                                 centering=(.60, .16))
        elif name == "lunar_orbit":
            try:
                source = self._load_lunar_source()
                if Image is None:
                    return self.tk_lunar_photo(size, background)
                photo = grade_lunar_orbit(source, size)
            except Exception:
                self._lunar_failed = True
                return self._make_photo("hero", size, background=background)
        elif Image is None:
            return self.tk_photo("results" if name == "macabre_results" else name, size, background, tint, recolor)
        elif name == "desktop":
            icon = desktop_icon(self.source)
            return ImageTk.PhotoImage(icon.resize(size, Image.Resampling.LANCZOS))
        else:
            crop = self.source.crop(REGIONS["results" if name == "macabre_results" else name])
            photo = ImageOps.fit(crop, size, Image.Resampling.LANCZOS, centering=(0.55, 0.46))
            if name == "macabre_results":
                photo = ImageOps.colorize(photo.convert("L"), "#211916", "#E5CFAB", mid="#89524A").convert("RGBA")
        if tint:
            opacity = photo.convert("L").point(lambda value: max(0, min(255, (value - 35) * 255 // 185)))
            photo = Image.new("RGBA", size, tint)
            photo.putalpha(opacity)
        elif background:
            veil = Image.new("RGBA", size, background)
            # Blend the left edge into the UI surface so overlay text stays readable.
            width, height = size
            opacity = Image.new("L", (width, 1))
            opacity.putdata(fade_opacity(width))
            veil.putalpha(opacity.resize((width, height)))
            photo = Image.alpha_composite(photo, veil)
        return ImageTk.PhotoImage(photo)

    def tk_lunar_photo(self, size, background):
        # No-Pillow fallback: approximate grade_lunar_orbit in pure Tk so the
        # sunset grading and left veil still apply without Pillow. Tk 8.6 only
        # offers per-pixel PhotoImage.get, so grade at half resolution (the
        # AssetSheet cache then reuses this result for this size).
        width, height = size
        source = self.lunar_source
        scale = max(1, round(max(source.width() / width, source.height() / height)))
        photo = source.subsample(scale)
        zoomed = min(photo.width(), photo.height()) > 100
        if zoomed:
            photo = photo.subsample(2)
        w, h = photo.width(), photo.height()
        bg = tuple(int(background[i:i + 2], 16) for i in (1, 3, 5)) if background else (0, 0, 0)
        fade = fade_opacity(w)
        sky_stops = ((0, "#12092B"), (.37, "#30134D"), (.67, "#9F295C"), (.85, "#ED704B"), (1, "#391537"))
        sky_rows = []
        for y in range(h):
            hex_color = color_at(sky_stops, y / max(1, h - 1))
            sky_rows.append(tuple(int(hex_color[i:i + 2], 16) for i in (1, 3, 5)))
        black, mid, white = (22, 12, 49), (191, 80, 127), (169, 247, 255)
        moon_table = []
        for lum in range(256):
            if lum <= 99:
                mix = lum / 99
                moon_table.append(tuple(round(black[c] + (mid[c] - black[c]) * mix) for c in range(3)))
            else:
                mix = (lum - 99) / 156
                moon_table.append(tuple(round(mid[c] + (white[c] - mid[c]) * mix) for c in range(3)))
        rows = []
        get_pixel = photo.get
        for y in range(h):
            sky = sky_rows[y]
            row = []
            for x in range(w):
                pixel = get_pixel(x, y)
                r, g, b = pixel[:3]
                lum = (r * 299 + g * 587 + b * 114) // 1000
                moon = moon_table[lum]
                detail = min(255, max(0, (lum - 9) * 4)) / 255
                graded = []
                for c, original in enumerate(pixel[:3]):
                    blended = 0.87 * moon[c] + 0.13 * original
                    graded.append(round(blended * detail + sky[c] * (1 - detail)))
                amount = fade[x] / 255 if x < len(fade) else 0
                if amount:
                    graded = [round(bg[c] * amount + graded[c] * (1 - amount)) for c in range(3)]
                row.append("#%02x%02x%02x" % tuple(graded))
            rows.append("{" + " ".join(row) + "}")
        output = tk.PhotoImage(width=w, height=h)
        output.put(" ".join(rows))
        return output.zoom(2, 2) if zoomed else output

    def tk_photo(self, name, size, background, tint, recolor=False):
        left, top, right, bottom = REGIONS[name]
        photo = tk.PhotoImage()
        if background:
            # Use a centered crop at native size to keep both the hero and the UI sharp.
            height = min(bottom - top, size[1])
            top += (bottom - top - height) // 3
            bottom = top + height
        scale = max(1, round(max((right - left) / size[0], (bottom - top) / size[1])))
        photo.tk.call(photo, "copy", self.source, "-from", left, top, right, bottom, "-subsample", scale, scale)
        if recolor:
            mask = [[max(photo.get(x, y)) < 48 for x in range(photo.width())] for y in range(photo.height())]
            photo.put(tint, to=(0, 0, photo.width(), photo.height()))
            for y, row in enumerate(mask):
                for x, transparent in enumerate(row):
                    if transparent:
                        photo.transparency_set(x, y, True)
        elif tint:
            for y in range(photo.height()):
                for x in range(photo.width()):
                    if max(photo.get(x, y)) < 48:
                        photo.transparency_set(x, y, True)
        return photo


def fade_opacity(width):
    return [round(255 * max(0, 1 - x / max(1, width * .58)) ** 2) for x in range(width)]


def grade_lunar_orbit(source, size):
    """Preserve lunar detail while giving the shadows, sky and lit rim their own tones."""
    width, height = size
    photo = ImageOps.fit(source, size, Image.Resampling.LANCZOS, centering=(1, .47))
    luminance = photo.convert("L")
    moon = ImageOps.colorize(luminance, "#160C31", "#A9F7FF", "#BF507F", midpoint=99)
    moon = Image.blend(moon, photo, .13)
    stops = ((0, "#12092B"), (.37, "#30134D"), (.67, "#9F295C"), (.85, "#ED704B"), (1, "#391537"))
    ramp = Image.new("RGB", (1, height))
    colors = [color_at(stops, y / max(1, height - 1)) for y in range(height)]
    ramp.putdata([tuple(int(color[i:i + 2], 16) for i in (1, 3, 5)) for color in colors])
    sky = ramp.resize(size)
    # Let the warmer sky show through the dark parts of the original image.
    detail = luminance.point(lambda value: min(255, max(0, (value - 9) * 4)))
    return Image.composite(moon, sky, detail).convert("RGBA")


def color_at(stops, fraction):
    for (start, first), (end, last) in zip(stops, stops[1:]):
        if fraction <= end:
            blend = (fraction - start) / (end - start)
            return "#" + "".join(
                f"{round(int(first[i:i + 2], 16) * (1 - blend) + int(last[i:i + 2], 16) * blend):02x}"
                for i in (1, 3, 5)
            )
    return stops[-1][1]


VICE_LOGO_STOPS = ((0, "#35E0FF"), (.38, "#FF3E9A"), (.72, "#FF8A3D"), (1, "#FFD166"))


def gradient_logo(path, size, stops=VICE_LOGO_STOPS):
    colors = [(position, tuple(bytes.fromhex(color[1:]))) for position, color in stops]
    segments = tuple(zip(colors, colors[1:]))

    def rgb_at(fraction):
        for (start, first), (end, last) in segments:
            if fraction <= end:
                mix = (fraction - start) / (end - start)
                return tuple(round(a * (1 - mix) + b * mix) for a, b in zip(first, last))
        return colors[-1][1]

    def rows(width, height):
        for y in range(height):
            # The square source has blank margins. Fit the diagonal to the mark.
            yield [rgb_at(max(0, 2 * (.55 * x / max(1, width - 1) +
                                      .45 * y / max(1, height - 1)) - .5)) for x in range(width)]

    if Image is None:
        source = tk.PhotoImage(file=path)
        photo = source.subsample(max(1, math.ceil(max(source.width(), source.height()) / size)))
        width, height = photo.width(), photo.height()
        mask = [[max(photo.get(x, y)) < 64 for x in range(width)] for y in range(height)]
        photo.put(" ".join("{" + " ".join("#%02x%02x%02x" % color for color in row) + "}"
                           for row in rows(width, height)))
        for y, row in enumerate(mask):
            for x, transparent in enumerate(row):
                if transparent:
                    photo.transparency_set(x, y, True)
        return photo
    with Image.open(path) as source:
        opacity = source.convert("L")
        opacity.thumbnail((size, size), Image.Resampling.LANCZOS)
    artwork = Image.new("RGB", opacity.size)
    artwork.putdata([color for row in rows(*opacity.size) for color in row])
    artwork.putalpha(opacity.point(lambda value: max(0, min(255, (value - 30) * 255 // 165))))
    return ImageTk.PhotoImage(artwork)


PALM_SHAPES = (
    ((-5, 0), (-8, -34), (-14, -68), (-27, -99), (-22, -102), (-9, -75), (0, -38), (5, 0)),
    ((-24, -97), (-48, -121), (-75, -118), (-99, -100), (-68, -108), (-44, -107)),
    ((-24, -97), (-35, -133), (-57, -146), (-81, -140), (-58, -135), (-42, -122)),
    ((-24, -97), (-16, -131), (5, -147), (37, -148), (12, -135), (-7, -117)),
    ((-24, -97), (4, -119), (36, -116), (58, -94), (31, -104), (7, -106)),
    ((-24, -97), (-6, -103), (15, -92), (28, -72), (9, -85), (-9, -89)),
)


def sunset_foreground(canvas, width, height, title_edge, accent):
    """Keep the foreground away from the title and the lit edge of the moon."""
    horizon = height - 17
    edge = max(title_edge, width * .66)
    room = max(0, width - edge)
    canvas.create_rectangle(0, horizon, width, height, fill="#0D0524", outline="")
    canvas.create_line(0, horizon, width, horizon, fill="#39677E")
    canvas.create_line(edge, horizon + 3, edge + room * .44, horizon + 3, fill=accent)
    canvas.palms = []
    for position, scale, mirror in ((.42, .48, -1), (.65, .68, 1)):
        scale *= min(1, room / 290, height / 177)
        if scale < .12:
            continue
        root = (edge + room * position, height)
        parts = []
        for shape in PALM_SHAPES:
            coords = tuple((x * scale * mirror, y * scale) for x, y in shape)
            item = canvas.create_polygon(0, 0, 0, 0, fill="#08031A", smooth=True, splinesteps=16)
            parts.append((item, coords))
        canvas.palms.append((root, parts))
    sway_palms(canvas)


def sway_palms(canvas, elapsed=None):
    for index, ((root_x, root_y), parts) in enumerate(canvas.palms):
        angle = .027 * math.sin(elapsed * (1.4 + .2 * index) + index) if elapsed is not None else 0
        cosine, sine = math.cos(angle), math.sin(angle)
        for item, points in parts:
            canvas.coords(item, *(coordinate for x, y in points
                                  for coordinate in (root_x + x * cosine - y * sine,
                                                     root_y + x * sine + y * cosine)))
