from pathlib import Path

from PIL import Image, ImageDraw, ImageFont


def main():
    root = Path(__file__).resolve().parents[1]
    tauri = root / "desktop" / "src-tauri"
    target = tauri / "installer"
    target.mkdir(exist_ok=True)
    with Image.open(tauri / "icons" / "128x128@2x.png") as image:
        icon = image.convert("RGBA")

    plum, lilac, peach, cloud = "#251A30", "#B394F7", "#F5A97C", "#F0EEF6"
    face = "segoeuib.ttf"

    def paste_icon(canvas, xy, size):
        mark = icon.resize((size, size), Image.Resampling.LANCZOS)
        canvas.paste(mark, xy, mark)

    def export(image, name):
        image.save(target / f"{name}.bmp")

    for name, width in (("nsis-header", 150), ("msi-banner", 493)):
        header = Image.new("RGB", (width, 57 if width == 150 else 58), cloud if width == 150 else "white")
        draw = ImageDraw.Draw(header)
        draw.rectangle((0, header.height - 3, width, header.height), fill=lilac)
        paste_icon(header, (width - 49, 6), 43)
        export(header, name)

    for name, width, height in (("nsis-sidebar", 164, 314), ("msi-dialog", 493, 312)):
        pane = Image.new("RGB", (width, height), "white")
        draw = ImageDraw.Draw(pane)
        draw.rectangle((0, 0, 163, height), fill=plum)
        draw.rectangle((0, height - 6, 163, height - 1), fill=lilac)
        paste_icon(pane, (37, 62), 90)
        draw.text((82, 177), "openSkydive", fill=cloud, font=ImageFont.truetype(face, 19), anchor="mm")
        draw.line((69, 205, 94, 205), fill=peach, width=2)
        export(pane, name)


if __name__ == "__main__":
    main()
