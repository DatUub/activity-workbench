"""Shared wheel animation for the Studio's canvases, tables and text editors."""
import math
import time
import tkinter as tk
from tkinter import ttk


class SmoothScrolling:
    """Route wheel input before Tk's native bindings can scroll a second time."""

    def __init__(self, root):
        self.root = root
        self.tag = f"SmoothScrolling:{id(self)}"
        self.animations = {}
        self.aqua = root.tk.call("tk", "windowingsystem") == "aqua"
        for sequence in ("<MouseWheel>", "<Button-4>", "<Button-5>"):
            root.bind_class(self.tag, sequence, self.wheel)
        for sequence in ("<ButtonPress-1>", "<KeyPress>"):
            root.bind_class(self.tag, sequence, self.cancel_all)
        for sequence in ("<Destroy>", "<Unmap>"):
            root.bind_class(self.tag, sequence, self.removed)
        root.bind_all("<Map>", self.mapped, add="+")

    def mapped(self, event):
        widget = event.widget
        if not isinstance(widget, tk.Misc):
            return
        tags = widget.bindtags()
        if self.tag not in tags:
            widget.bindtags((tags[0], self.tag, *tags[1:]))

    def target(self, widget):
        while isinstance(widget, tk.Misc):
            # Selectors retain their native wheel behavior.
            if isinstance(widget, (ttk.Combobox, ttk.Spinbox, tk.Spinbox, tk.Listbox)):
                return None
            if isinstance(widget, (tk.Text, ttk.Treeview)):
                return widget
            if isinstance(widget, tk.Canvas) and getattr(widget, "smooth_scroll", False):
                return widget
            widget = widget.master
        return None

    def wheel(self, event):
        if event.state & 0x5:  # Preserve Shift-horizontal and Control-wheel gestures.
            self.cancel_all()
            return None
        widget = self.target(event.widget)
        if widget is None:
            return None
        if event.num in (4, 5):
            pixels = -72 if event.num == 4 else 72
        else:
            pixels = -float(event.delta) * (8 if self.aqua else 72 / 120)
        if pixels:
            self.scroll(widget, pixels)
        return "break"

    def scroll(self, widget, pixels):
        first, last = widget.yview()
        visible = last - first
        if visible <= 0 or visible >= 1:
            self.cancel(widget)
            return
        extent = max(1, widget.winfo_height()) / visible
        if isinstance(widget, tk.Canvas):
            region = widget.tk.splitlist(widget.cget("scrollregion"))
            if len(region) == 4:
                extent = max(1, float(region[3]) - float(region[1]))
        previous = self.animations.get(widget)
        target = previous["target"] if previous else first
        if previous and pixels * previous["direction"] < 0:
            target = first
        target = min(1 - visible, max(0, target + pixels / extent))
        if previous:
            # Keep the existing frame deadline: fast trackpads must not debounce it.
            if pixels * previous["direction"] < 0:
                previous["position"] = first
            previous.update(target=target, direction=pixels, extent=extent)
            return
        if abs(target - first) * extent < 0.5:
            return
        state = {"position": first, "target": target,
                 "direction": pixels, "extent": extent, "time": time.monotonic(), "timer": None,
                 # Native tables redraw whole rows; limit that more expensive work.
                 "frame_ms": 32 if isinstance(widget, ttk.Treeview) else 16}
        self.animations[widget] = state
        state["timer"] = self.root.after(state["frame_ms"], lambda: self.tick(widget))

    def tick(self, widget):
        state = self.animations.get(widget)
        if state is None:
            return
        try:
            if not widget.winfo_exists() or not widget.winfo_ismapped():
                self.cancel(widget)
                return
            now = time.monotonic()
            blend = 1 - math.exp(-(now - state["time"]) / 0.055)
            state["time"] = now
            state["position"] += (state["target"] - state["position"]) * blend
            done = abs(state["target"] - state["position"]) * state["extent"] < 0.5
            widget.yview_moveto(state["target"] if done else state["position"])
            if done:
                self.animations.pop(widget, None)
            else:
                state["timer"] = self.root.after(state["frame_ms"], lambda: self.tick(widget))
        except tk.TclError:
            self.cancel(widget)

    def cancel(self, widget):
        state = self.animations.pop(widget, None)
        if state and state["timer"]:
            self.root.after_cancel(state["timer"])

    def cancel_all(self, event=None):
        for widget in list(self.animations):
            self.cancel(widget)

    def removed(self, event):
        self.cancel(event.widget)
