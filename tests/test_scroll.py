"""Exercise real Tk event routing and animation, without starting benchmarks."""
import sys
import time
import gc
import weakref
import tkinter as tk
import unittest
from pathlib import Path
from tkinter import ttk

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from bench_scroll import SmoothScrolling


class ScrollTests(unittest.TestCase):
    def setUp(self):
        self.root = tk.Tk()
        self.root.geometry("400x240+20000+20000")
        self.errors = []
        self.root.report_callback_exception = lambda *args: self.errors.append(args)
        self.scroll = SmoothScrolling(self.root)
        self.canvas = tk.Canvas(self.root, highlightthickness=0, scrollregion=(0, 0, 380, 3000))
        self.canvas.smooth_scroll = True
        self.canvas.pack(fill="both", expand=True)
        self.content = tk.Frame(self.canvas)
        self.label = tk.Label(self.content, text="Scroll over a child")
        self.label.pack()
        self.canvas.create_window(0, 0, window=self.content, anchor="nw")
        self.root.update()

    def tearDown(self):
        self.scroll.cancel_all()
        self.root.destroy()
        self.assertEqual(self.errors, [])

    def settle(self, milliseconds=500):
        self.root.after(milliseconds, self.root.quit)
        self.root.mainloop()

    def test_child_wheel_is_animated_and_small_deltas_are_preserved(self):
        self.label.event_generate("<MouseWheel>", delta=-30)
        self.assertEqual(self.canvas.yview()[0], 0)
        self.settle(35)
        middle = self.canvas.canvasy(0)
        self.assertGreater(middle, 0)
        self.assertLess(middle, 18)
        self.settle()
        self.assertAlmostEqual(self.canvas.canvasy(0), 18, delta=1)

    def test_burst_accumulates_and_clamps_at_edges(self):
        for _ in range(5):
            self.label.event_generate("<MouseWheel>", delta=-120)
        self.settle()
        self.assertAlmostEqual(self.canvas.canvasy(0), 360, delta=1)
        self.scroll.scroll(self.canvas, 100000)
        self.settle(800)
        self.assertAlmostEqual(self.canvas.yview()[1], 1, places=3)
        self.scroll.scroll(self.canvas, -100000)
        self.settle(800)
        self.assertEqual(self.canvas.yview()[0], 0)

    def test_reversal_responds_immediately(self):
        self.canvas.yview_moveto(0.4)
        self.scroll.scroll(self.canvas, 400)
        self.settle(40)
        before = self.canvas.yview()[0]
        self.scroll.scroll(self.canvas, -72)
        self.settle()
        self.assertLess(self.canvas.yview()[0], before)

    def test_text_owns_wheel_without_scrolling_outer_page(self):
        editor = tk.Text(self.content, height=6, width=30)
        editor.pack()
        editor.insert("1.0", "line\n" * 100)
        self.root.update()
        editor.event_generate("<MouseWheel>", delta=-120)
        self.assertEqual(editor.yview()[0], 0)
        self.settle()
        self.assertGreater(editor.yview()[0], 0)
        self.assertEqual(self.canvas.yview()[0], 0)

    def test_tables_in_dialogs_receive_wheel_animation(self):
        dialog = tk.Toplevel(self.root)
        dialog.geometry("300x200+20000+20000")
        tree = ttk.Treeview(dialog)
        tree.pack(fill="both", expand=True)
        for index in range(100):
            tree.insert("", "end", text=str(index))
        self.root.update()
        tree.event_generate("<MouseWheel>", delta=-120)
        self.assertEqual(tree.yview()[0], 0)
        self.settle()
        self.assertGreater(tree.yview()[0], 0)
        dialog.destroy()

    def test_destroy_during_animation_leaves_no_callback(self):
        self.scroll.scroll(self.canvas, 72)
        self.canvas.destroy()
        self.settle()
        self.assertEqual(self.scroll.animations, {})

    def test_click_cancels_pending_motion(self):
        self.scroll.scroll(self.canvas, 72)
        self.label.event_generate("<ButtonPress-1>")
        self.settle()
        self.assertEqual(self.canvas.yview()[0], 0)
        self.assertEqual(self.scroll.animations, {})

    def test_non_scrollable_content_does_not_animate(self):
        self.canvas.configure(scrollregion=(0, 0, 100, 100))
        self.scroll.scroll(self.canvas, 72)
        self.assertEqual(self.scroll.animations, {})

    def test_fast_trackpad_moves_before_input_stops(self):
        stop = time.perf_counter() + 0.3
        def wheel():
            self.label.event_generate("<MouseWheel>", delta=-30)
            if time.perf_counter() < stop:
                self.root.after(4, wheel)
        wheel()
        self.settle(150)
        self.assertGreater(self.canvas.yview()[0], 0)
        self.settle(800)
        self.assertEqual(self.scroll.animations, {})

    def test_boundary_input_schedules_no_animation(self):
        for _ in range(100):
            self.label.event_generate("<MouseWheel>", delta=120)
        self.assertEqual(self.scroll.animations, {})
        self.assertFalse(self.root.tk.call("after", "info"))

    def test_repeated_page_replacement_releases_widgets_and_timers(self):
        references = []
        for _ in range(100):
            canvas = tk.Canvas(self.root, scrollregion=(0, 0, 400, 5000))
            canvas.smooth_scroll = True
            canvas.place(x=0, y=0, width=300, height=200)
            self.root.update_idletasks()
            references.append(weakref.ref(canvas))
            self.scroll.scroll(canvas, 120)
            canvas.destroy()
        del canvas
        gc.collect()
        self.assertTrue(all(reference() is None for reference in references))
        self.assertEqual(self.scroll.animations, {})
        self.assertFalse(self.root.tk.call("after", "info"))

    def test_input_burst_keeps_one_pending_frame(self):
        for _ in range(1000):
            self.scroll.scroll(self.canvas, 0.6)
        self.assertEqual(len(self.scroll.animations), 1)
        self.assertEqual(len(self.root.tk.call("after", "info")), 1)
        self.root.withdraw()
        self.root.update()
        self.assertEqual(self.scroll.animations, {})
        self.assertFalse(self.root.tk.call("after", "info"))


if __name__ == "__main__":
    unittest.main()
