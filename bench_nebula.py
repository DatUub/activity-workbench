"""Pillow rendering for the Nebula Odyssey backdrop."""
import random

try:
    from PIL import Image, ImageChops, ImageDraw, ImageFilter, ImageOps
except ImportError:
    Image = None


def nebula_beacon(hero_box):
    left, top, right, bottom = hero_box
    span = right - left
    return left + span * .84, top + (bottom - top) * .43, min(1.12, max(.68, span / 980))


def nebula_sky(source, size, background):
    """Build the moon, clouds, stars and ridge at a reusable reference size."""
    width, height = size
    crop = source.crop((source.width * .40, 0, source.width, source.height))
    moon = crop.resize((width, max(1, round(height * 1.11))), Image.Resampling.BILINEAR)
    # Extend edge pixels before rotating to keep the source rectangle out of view.
    pad = max(1, round(max(width, height) * .32))
    extended = Image.new("RGB", (width + pad * 2, moon.height + pad * 2))
    extended.paste(moon, (pad, pad))
    extended.paste(moon.crop((0, 0, 1, moon.height)).resize((pad, moon.height)), (0, pad))
    extended.paste(moon.crop((width - 1, 0, width, moon.height)).resize((pad, moon.height)),
                   (pad + width, pad))
    row_width = extended.width
    extended.paste(extended.crop((0, pad, row_width, pad + 1)).resize((row_width, pad)), (0, 0))
    end = pad + moon.height
    extended.paste(extended.crop((0, end - 1, row_width, end)).resize((row_width, pad)), (0, end))
    moon = extended.rotate(-16, resample=Image.Resampling.BILINEAR, center=(pad + width * .83, pad + height * .39),
                           fillcolor=background).crop((pad, pad, pad + width, pad + height))
    graded = ImageOps.colorize(moon.convert("L"), "#02020B", "#DCEAFF", "#355679", midpoint=91)
    moon = Image.blend(moon, graded, .58)
    scene = Image.new("RGB", size, background)
    radial = Image.radial_gradient("L").point(lambda level: round((1 - level / 255) ** 2.6 * 255))
    for x, y, radius_x, radius_y, color in (
        (.09, .12, .43, .45, "#5535A1"),
        (.49, .04, .48, .30, "#462778"),
        (.67, .21, .42, .28, "#116A70"),
        (.50, .47, .58, .41, "#3E267D"),
        (.24, .73, .40, .38, "#104D64"),
        (.83, .83, .51, .48, "#302069"),
    ):
        cloud_size = max(2, round(width * 2 * radius_x)), max(2, round(height * 2 * radius_y))
        mask = radial.resize(cloud_size, Image.Resampling.BILINEAR)
        scene.paste(color, (round(x * width - cloud_size[0] / 2), round(y * height - cloud_size[1] / 2)), mask)
    scene = ImageChops.screen(scene, moon)
    draw = ImageDraw.Draw(scene, "RGBA")
    rng = random.Random(41)
    for _ in range(390):
        x, y = rng.randrange(width), rng.randrange(height)
        if max(moon.getpixel((x, y))) < 50:
            alpha = rng.randrange(43, 155)
            draw.point((x, y), fill=(192, 207, 255, alpha))
            if alpha > 144:
                draw.point((x + 1, y), fill=(153, 204, 250, 55))

    # The far ridge crosses the full scene, below the moon and field of stars.
    ridge = [(round(x * width), round(y * height)) for x, y in (
        (0, .96), (.06, .95), (.13, .92), (.19, .945), (.26, .925), (.37, .95), (.48, .917),
        (.55, .906), (.64, .932), (.74, .908), (.81, .877), (.87, .904), (.94, .861), (1, .883),
    )]
    draw.polygon(ridge + [(width, height), (0, height)], fill=(8, 6, 22, 255))
    draw.line(ridge, fill=(128, 114, 202, 130))
    return scene


def nebula_backdrop(sky, size, hero_box, background, fade_opacity):
    """Fit the cached sky and composite the hero elements at half resolution."""
    width, height = (max(1, (length + 1) // 2) for length in size)
    scene = sky.resize((width, height), Image.Resampling.BILINEAR)
    left, top, right, bottom = (coordinate / 2 for coordinate in hero_box)
    hero_width = max(1, round(right - left))
    hero_height = max(1, round(bottom - top))
    opacity = Image.new("L", (hero_width, 1))
    opacity.putdata(fade_opacity(hero_width))
    veil = opacity.resize((hero_width, hero_height))
    scene.paste(background, (round(left), round(top), round(left) + hero_width, round(top) + hero_height),
                veil)
    if hero_width < 96 or hero_height < 38:
        return scene

    draw = ImageDraw.Draw(scene, "RGBA")
    for fraction_x, fraction_y, length in ((.69, .18, 55), (.63, .78, 35)):
        head_x = left + fraction_x * hero_width
        head_y = top + fraction_y * hero_height
        for step in range(12):
            start = length * (1 - step / 12)
            end = length * (1 - (step + 1) / 12)
            draw.line((head_x - start, head_y + start * .32, head_x - end, head_y + end * .32),
                      fill=(163, 218, 255, 14 + step * 13))
        draw.ellipse((head_x - 2, head_y - 2, head_x + 2, head_y + 2), fill=(163, 218, 255, 100))
        draw.point((head_x, head_y), fill="white")

    x, y, scale = nebula_beacon(hero_box)
    x, y, scale = x / 2, y / 2, scale / 2

    def point(dx, dy):
        return x + dx * scale, y + dy * scale

    def box(x1, y1, x2, y2):
        return (*point(x1, y1), *point(x2, y2))

    draw.line([point(-53, 24), point(53, 24)], fill="#9BBAD1")
    for side in (-1, 1):
        draw.polygon([point(side * a, b) for a, b in ((24, 15), (65, 21), (62, 39), (24, 32))],
                     fill="#0B1B36", outline="#7AB5D7")
        for offset in (36, 48):
            draw.line([point(side * offset, 17 + (offset - 24) / 6),
                       point(side * (offset - 2), 34 + (offset - 24) / 6)], fill="#315578")
    draw.rounded_rectangle(box(-12, 13, 12, 39), radius=max(1, 5 * scale),
                           fill="#0A0D1F", outline="#C9D6E8")
    draw.rounded_rectangle(box(-7, 38, 7, 48), radius=max(1, 3 * scale),
                           fill="#0A0D1F", outline="#7A9DB6")
    draw.line([point(0, 2), point(0, 13)], fill="#9BBAD1")
    draw.line([point(-7, 23), point(7, 23)], fill="#7DD3FC")
    draw.ellipse(box(-5, -5, 5, 5), fill=(125, 211, 252, 96))
    draw.ellipse(box(-2, -2, 2, 2), fill="#E7F9FF")
    return scene


def nebula_glass(scene, tint):
    """Blur once across the scene so panel boundaries sample the same blur."""
    return Image.blend(scene.filter(ImageFilter.GaussianBlur(7)), Image.new("RGB", scene.size, tint), .60)


def nebula_slice(scene, box, fill):
    """Map full-size layout coordinates to a bounded, tinted half-size scene."""
    x, y, right, bottom = box
    width, height = right - x, bottom - y
    size = width, height
    if x >= 0 and y >= 0 and right <= scene.width * 2 and bottom <= scene.height * 2:
        return scene.resize(size, Image.Resampling.BILINEAR, box=(x / 2, y / 2, right / 2, bottom / 2))
    # Pillow's affine transform samples out-of-bounds pixels using the surface tint.
    return scene.transform(size, Image.Transform.AFFINE, (.5, 0, x / 2, 0, .5, y / 2),
                           resample=Image.Resampling.BILINEAR, fillcolor=fill)
