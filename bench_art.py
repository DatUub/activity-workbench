"""LUNA artwork regions in the supplied 2000 × 1125 asset sheet."""
import tkinter as tk

try:
    from PIL import Image, ImageDraw, ImageOps, ImageTk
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


def desktop_icon(sheet):
    icon = sheet.crop(REGIONS["desktop"]).convert("RGBA")
    mask = Image.new("L", icon.size)
    ImageDraw.Draw(mask).rounded_rectangle((1, 1, icon.width - 2, icon.height - 2), radius=64, fill=255)
    icon.putalpha(mask)
    return icon


class AssetSheet:
    def __init__(self, path):
        if Image is None:
            self.source = tk.PhotoImage(file=path)
        else:
            with Image.open(path) as source:
                self.source = source.convert("RGBA")

    def photo(self, name, size, *, background=None, tint=None):
        if Image is None:
            return self.tk_photo(name, size, background, tint)
        if name == "desktop":
            icon = desktop_icon(self.source)
            return ImageTk.PhotoImage(icon.resize(size, Image.Resampling.LANCZOS))
        crop = self.source.crop(REGIONS[name])
        photo = ImageOps.fit(crop, size, Image.Resampling.LANCZOS, centering=(0.55, 0.46))
        if tint:
            opacity = photo.convert("L").point(lambda value: max(0, min(255, (value - 35) * 255 // 185)))
            photo = Image.new("RGBA", size, tint)
            photo.putalpha(opacity)
        elif background:
            veil = Image.new("RGBA", size, background)
            # Blend the left edge into the UI surface so overlay text stays readable.
            width, height = size
            opacity = Image.new("L", (width, 1))
            opacity.putdata([round(255 * max(0, 1 - x / max(1, width * .58)) ** 2) for x in range(width)])
            veil.putalpha(opacity.resize((width, height)))
            photo = Image.alpha_composite(photo, veil)
        return ImageTk.PhotoImage(photo)

    def tk_photo(self, name, size, background, tint):
        left, top, right, bottom = REGIONS[name]
        photo = tk.PhotoImage()
        if background:
            # Use a centered crop at native size to keep both the hero and the UI sharp.
            height = min(bottom - top, size[1])
            top += (bottom - top - height) // 3
            bottom = top + height
        scale = max(1, round(max((right - left) / size[0], (bottom - top) / size[1])))
        photo.tk.call(photo, "copy", self.source, "-from", left, top, right, bottom, "-subsample", scale, scale)
        if tint:
            for y in range(photo.height()):
                for x in range(photo.width()):
                    if max(photo.get(x, y)) < 48:
                        photo.transparency_set(x, y, True)
        return photo
