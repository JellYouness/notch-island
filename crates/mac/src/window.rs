//! The island's window on one screen: a panel that never takes the focus from other apps,
//! the pixels on it, and what the pointer and the keyboard do there.

use crate::island;
use crate::thumbs::{color_space, pixel_format};
use island_core::notes::Edit;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject, Sel};
use objc2::{AllocAnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::*;
use objc2_core_foundation::{CFData, CGFloat, CGPoint, CGRect, CGSize};
use objc2_core_graphics::{CGColorRenderingIntent, CGDataProvider, CGImage};
use objc2_foundation::*;
use objc2_quartz_core::{CADisplayLink, CALayer, CATransaction, kCACornerCurveContinuous};
use std::cell::{Cell, RefCell};

thread_local! {
    /// The person is writing on the island, so it may have the keyboard.
    static WRITING: Cell<bool> = const { Cell::new(false) };
}

define_class!(
    #[unsafe(super(NSPanel))]
    #[thread_kind = MainThreadOnly]
    #[name = "JazeeraNotchPanel"]
    struct Panel;

    impl Panel {
        #[unsafe(method(canBecomeKeyWindow))]
        fn can_become_key(&self) -> bool {
            WRITING.get()
        }

        /// Windows are otherwise kept below the menu bar.
        #[unsafe(method(constrainFrameRect:toScreen:))]
        fn constrain(&self, frame: NSRect, _screen: Option<&NSScreen>) -> NSRect {
            frame
        }

        #[unsafe(method(resignKeyWindow))]
        fn resign_key(&self) {
            // SAFETY: the same method of the class above.
            let _: () = unsafe { msg_send![super(self), resignKeyWindow] };
            if WRITING.get() {
                dispatch2::DispatchQueue::main().exec_async(island::unfocused);
            }
        }
    }
);

#[derive(Default)]
pub struct Input {
    /// An accent that waits for its letter.
    marked: RefCell<String>,
}

define_class!(
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "JazeeraNotchView"]
    #[ivars = Input]
    pub struct View;

    unsafe impl NSObjectProtocol for View {}

    impl View {
        #[unsafe(method(acceptsFirstMouse:))]
        fn accepts_first_mouse(&self, _event: Option<&NSEvent>) -> bool {
            true
        }

        #[unsafe(method(acceptsFirstResponder))]
        fn accepts_first_responder(&self) -> bool {
            true
        }

        #[unsafe(method(mouseEntered:))]
        fn mouse_entered(&self, event: &NSEvent) {
            island::mouse_move(self, self.place(event), false);
        }

        #[unsafe(method(mouseMoved:))]
        fn mouse_moved(&self, event: &NSEvent) {
            island::mouse_move(self, self.place(event), false);
        }

        #[unsafe(method(mouseExited:))]
        fn mouse_exited(&self, _event: &NSEvent) {
            island::mouse_left(self);
        }

        #[unsafe(method(mouseDragged:))]
        fn mouse_dragged(&self, event: &NSEvent) {
            island::mouse_move(self, self.place(event), true);
        }

        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, event: &NSEvent) {
            island::mouse_down(self, self.place(event));
        }

        #[unsafe(method(mouseUp:))]
        fn mouse_up(&self, event: &NSEvent) {
            island::mouse_up(self, self.place(event));
        }

        #[unsafe(method(rightMouseDown:))]
        fn right_mouse_down(&self, _event: &NSEvent) {
            island::menu(self);
        }

        #[unsafe(method(scrollWheel:))]
        fn scroll_wheel(&self, event: &NSEvent) {
            island::scroll(self, event.scrollingDeltaY(), event.hasPreciseScrollingDeltas());
        }

        #[unsafe(method(keyDown:))]
        fn key_down(&self, event: &NSEvent) {
            self.interpretKeyEvents(&NSArray::from_slice(&[event]));
        }

        #[unsafe(method(performKeyEquivalent:))]
        fn key_equivalent(&self, event: &NSEvent) -> bool {
            let command = event.modifierFlags().contains(NSEventModifierFlags::Command);
            let key = event.charactersIgnoringModifiers().map(|c| c.to_string());
            let paste = WRITING.get() && command && key.as_deref() == Some("v");
            if paste && let Some(text) = crate::clipboard::read(true) {
                island::write(self, &text);
            }
            paste
        }

        #[unsafe(method(tick:))]
        fn tick(&self, _link: &CADisplayLink) {
            island::next_frame(self);
        }

        #[unsafe(method(picked:))]
        fn picked(&self, item: &NSMenuItem) {
            island::picked(self, item.tag());
        }
    }

    unsafe impl NSDraggingDestination for View {
        #[unsafe(method(draggingEntered:))]
        fn dragging_entered(&self, _info: &ProtocolObject<dyn NSDraggingInfo>) -> NSDragOperation {
            answer(island::drag_over(self, true))
        }

        #[unsafe(method(draggingUpdated:))]
        fn dragging_updated(&self, _info: &ProtocolObject<dyn NSDraggingInfo>) -> NSDragOperation {
            answer(island::is_dragging(self))
        }

        #[unsafe(method(draggingExited:))]
        fn dragging_exited(&self, _info: Option<&ProtocolObject<dyn NSDraggingInfo>>) {
            island::drag_over(self, false);
        }

        #[unsafe(method(performDragOperation:))]
        fn perform_drag(&self, info: &ProtocolObject<dyn NSDraggingInfo>) -> bool {
            island::drag_over(self, false);
            let items = info.draggingPasteboard().pasteboardItems();
            // SAFETY: a constant of the system.
            let kind = unsafe { NSPasteboardTypeFileURL };
            let path = |item: Retained<NSPasteboardItem>| {
                let url = NSURL::URLWithString(&*item.stringForType(kind)?)?;
                // A file may be named by a number instead of its path.
                Some(url.filePathURL()?.path()?.to_string())
            };
            let paths: Vec<String> = items.iter().flat_map(|i| i.iter()).filter_map(path).collect();
            let any = !paths.is_empty();
            if any {
                island::dropped(self, paths);
            }
            any
        }
    }

    unsafe impl NSDraggingSource for View {
        /// Never "move": the original belongs where the person left it.
        #[unsafe(method(draggingSession:sourceOperationMaskForDraggingContext:))]
        fn dragging_mask(&self, _session: &NSDraggingSession, _context: NSDraggingContext) -> NSDragOperation {
            NSDragOperation::Copy | NSDragOperation::Link | NSDragOperation::Generic
        }

        #[unsafe(method(draggingSession:endedAtPoint:operation:))]
        fn dragging_ended(&self, _session: &NSDraggingSession, _at: NSPoint, _operation: NSDragOperation) {
            island::drag_out_ended();
        }
    }

    unsafe impl NSTextInputClient for View {
        #[unsafe(method(insertText:replacementRange:))]
        fn insert_text(&self, text: &AnyObject, _range: NSRange) {
            self.ivars().marked.borrow_mut().clear();
            island::write(self, &plain(text));
        }

        #[unsafe(method(doCommandBySelector:))]
        fn do_command(&self, command: Sel) {
            let edit = [
                (sel!(moveLeft:), Edit::Left),
                (sel!(moveRight:), Edit::Right),
                (sel!(moveToBeginningOfLine:), Edit::Home),
                (sel!(moveToLeftEndOfLine:), Edit::Home),
                (sel!(scrollToBeginningOfDocument:), Edit::Home),
                (sel!(moveToEndOfLine:), Edit::End),
                (sel!(moveToRightEndOfLine:), Edit::End),
                (sel!(scrollToEndOfDocument:), Edit::End),
                (sel!(deleteBackward:), Edit::Back),
                (sel!(deleteWordBackward:), Edit::BackWord),
                (sel!(deleteToBeginningOfLine:), Edit::BackWord),
                (sel!(deleteForward:), Edit::Delete),
            ];
            if let Some((_, edit)) = edit.into_iter().find(|e| e.0 == command) {
                island::edit(self, edit);
            } else if command == sel!(insertNewline:) || command == sel!(insertLineBreak:) {
                let shift = NSEvent::modifierFlags_class().contains(NSEventModifierFlags::Shift);
                island::enter(self, shift);
            } else if command == sel!(cancelOperation:) {
                island::escape(self);
            }
        }

        #[unsafe(method(setMarkedText:selectedRange:replacementRange:))]
        fn set_marked_text(&self, text: &AnyObject, _selected: NSRange, _range: NSRange) {
            *self.ivars().marked.borrow_mut() = plain(text);
        }

        #[unsafe(method(unmarkText))]
        fn unmark_text(&self) {
            self.ivars().marked.borrow_mut().clear();
        }

        #[unsafe(method(selectedRange))]
        fn selected_range(&self) -> NSRange {
            NSRange::new(0, 0)
        }

        #[unsafe(method(markedRange))]
        fn marked_range(&self) -> NSRange {
            match self.ivars().marked.borrow().encode_utf16().count() {
                0 => NSRange::new(NSNotFound as usize, 0),
                length => NSRange::new(0, length),
            }
        }

        #[unsafe(method(hasMarkedText))]
        fn has_marked_text(&self) -> bool {
            !self.ivars().marked.borrow().is_empty()
        }

        #[unsafe(method_id(attributedSubstringForProposedRange:actualRange:))]
        fn substring(&self, _range: NSRange, _actual: *mut NSRange) -> Option<Retained<NSAttributedString>> {
            None
        }

        #[unsafe(method_id(validAttributesForMarkedText))]
        fn valid_attributes(&self) -> Retained<NSArray<NSAttributedStringKey>> {
            NSArray::new()
        }

        /// Where the list of accents and characters opens.
        #[unsafe(method(firstRectForCharacterRange:actualRange:))]
        fn first_rect(&self, _range: NSRange, _actual: *mut NSRange) -> NSRect {
            let frame = self.window().map_or(NSRect::ZERO, |w| w.frame());
            let middle = frame.origin.x + frame.size.width / 2.0;
            NSRect::new(NSPoint::new(middle, frame.origin.y), NSSize::ZERO)
        }

        #[unsafe(method(characterIndexForPoint:))]
        fn character_index(&self, _point: NSPoint) -> usize {
            0
        }
    }
);

fn answer(accept: bool) -> NSDragOperation {
    if accept {
        NSDragOperation::Copy
    } else {
        NSDragOperation::None
    }
}

/// Text from the keyboard comes with or without attributes.
fn plain(text: &AnyObject) -> String {
    let attributed = text.downcast_ref::<NSAttributedString>().map(|t| t.string());
    let text = attributed.as_deref().or(text.downcast_ref::<NSString>());
    text.map(|t| t.to_string()).unwrap_or_default()
}

impl View {
    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(Input::default());
        // SAFETY: the usual initialiser of a view.
        unsafe { msg_send![super(this), initWithFrame: NSRect::ZERO] }
    }

    /// Where the pointer is, from the window's top left corner.
    fn place(&self, event: &NSEvent) -> (f32, f32) {
        let p = event.locationInWindow();
        (p.x as f32, (self.frame().size.height - p.y) as f32)
    }

    /// What tells one window from another.
    pub fn key(&self) -> usize {
        std::ptr::from_ref(self) as usize
    }
}

/// The part of the window that shows what is behind it, blurred.
#[derive(Clone, Copy, PartialEq)]
pub struct Glass {
    /// Its left, top, width and height, from the window's top left corner.
    pub area: [f64; 4],
    pub radius: f64,
    /// Its top edge is beyond that of the screen.
    pub hanging: bool,
}

/// The window for work that makes the system call back into the island.
#[derive(Clone)]
pub struct Handle {
    panel: Retained<Panel>,
    pub view: Retained<View>,
}

pub struct Window {
    handle: Handle,
    glass: Option<(Retained<NSVisualEffectView>, Glass)>,
    link: Option<Retained<CADisplayLink>>,
}

impl std::ops::Deref for Window {
    type Target = Handle;

    fn deref(&self) -> &Handle {
        &self.handle
    }
}

impl Window {
    pub fn handle(&self) -> Handle {
        self.handle.clone()
    }

    pub fn new(mtm: MainThreadMarker) -> Self {
        let style = NSWindowStyleMask::Borderless | NSWindowStyleMask::NonactivatingPanel;
        let frame = NSRect::new(NSPoint::ZERO, NSSize::new(1.0, 1.0));
        // SAFETY: the usual initialiser of a panel.
        let panel: Retained<Panel> = unsafe {
            msg_send![Panel::alloc(mtm), initWithContentRect: frame, styleMask: style,
                backing: NSBackingStoreType::Buffered, defer: false]
        };
        // SAFETY: we keep it, so it must not release itself.
        unsafe { panel.setReleasedWhenClosed(false) };
        panel.setTitle(ns_string!("Jazeera Notch"));
        panel.setOpaque(false);
        panel.setBackgroundColor(Some(&NSColor::clearColor()));
        panel.setHasShadow(false);
        panel.setHidesOnDeactivate(false);
        panel.setAnimationBehavior(NSWindowAnimationBehavior::None);
        // Above the menu bar and its icons, below its menus.
        panel.setLevel(NSStatusWindowLevel + 2);
        // On every space but those of apps in full screen.
        panel.setCollectionBehavior(
            NSWindowCollectionBehavior::CanJoinAllSpaces
                | NSWindowCollectionBehavior::Stationary
                | NSWindowCollectionBehavior::IgnoresCycle,
        );
        let ground = NSView::initWithFrame(NSView::alloc(mtm), frame);
        ground.setWantsLayer(true);
        let view = View::new(mtm);
        let layer = CALayer::new();
        layer.setGeometryFlipped(false);
        view.setLayer(Some(&layer));
        view.setWantsLayer(true);
        let sizes =
            NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewHeightSizable;
        view.setFrame(frame);
        view.setAutoresizingMask(sizes);
        ground.addSubview(&view);
        panel.setContentView(Some(&ground));
        let follow = NSTrackingAreaOptions::MouseEnteredAndExited
            | NSTrackingAreaOptions::MouseMoved
            | NSTrackingAreaOptions::ActiveAlways
            | NSTrackingAreaOptions::InVisibleRect;
        // SAFETY: the view outlives its tracking area.
        unsafe {
            let area = NSTrackingArea::initWithRect_options_owner_userInfo(
                NSTrackingArea::alloc(),
                NSRect::ZERO,
                follow,
                Some(&view),
                None,
            );
            view.addTrackingArea(&area);
            view.registerForDraggedTypes(&NSArray::from_slice(&[NSPasteboardTypeFileURL]));
        }
        Self {
            handle: Handle { panel, view },
            glass: None,
            link: None,
        }
    }

    pub fn show(&self) {
        self.panel.orderFrontRegardless();
    }

    pub fn close(&mut self) {
        self.stop_frames();
        self.panel.orderOut(None);
    }

    /// The pointer, from the window's top left corner.
    pub fn pointer(&self) -> (f32, f32) {
        let (p, frame) = (NSEvent::mouseLocation(), self.panel.frame());
        let top = frame.origin.y + frame.size.height;
        ((p.x - frame.origin.x) as f32, (top - p.y) as f32)
    }

    /// Shows these pixels at `frame`, all in one step.
    pub fn present(&mut self, frame: CGRect, w: usize, px: &[u32], glass: Option<Glass>) {
        // SAFETY: any pixels are valid bytes.
        let bytes = unsafe { std::slice::from_raw_parts(px.as_ptr().cast::<u8>(), px.len() * 4) };
        let provider = CGDataProvider::with_cf_data(Some(&CFData::from_bytes(bytes)));
        // SAFETY: the data has `h` rows of `w` pixels.
        let image = unsafe {
            CGImage::new(
                w,
                px.len() / w.max(1),
                8,
                32,
                w * 4,
                color_space().as_deref(),
                pixel_format(),
                provider.as_deref(),
                std::ptr::null(),
                false,
                CGColorRenderingIntent::RenderingIntentDefault,
            )
        };
        CATransaction::begin();
        CATransaction::setDisableActions(true);
        if self.panel.frame() != frame {
            self.panel.setFrame_display(frame, false);
        }
        if let Some(layer) = self.view.layer() {
            let image: Option<&AnyObject> = image.as_deref().map(|i| i.as_ref());
            // SAFETY: a picture is what a layer can show.
            unsafe { layer.setContents(image) };
        }
        self.set_glass(glass, frame.size);
        CATransaction::commit();
    }

    fn set_glass(&mut self, glass: Option<Glass>, window: CGSize) {
        let Some(glass) = glass else {
            if let Some((view, _)) = self.glass.take() {
                view.removeFromSuperview();
            }
            return;
        };
        let new = self.glass.is_none();
        let Handle { panel, view: drawing } = &self.handle;
        let (view, before) = self.glass.get_or_insert_with(|| {
            let view = NSVisualEffectView::new(panel.mtm());
            view.setBlendingMode(NSVisualEffectBlendingMode::BehindWindow);
            view.setMaterial(NSVisualEffectMaterial::HUDWindow);
            view.setState(NSVisualEffectState::Active);
            // SAFETY: a constant of the system.
            let dark = NSAppearance::appearanceNamed(unsafe { NSAppearanceNameDarkAqua });
            view.setAppearance(dark.as_deref());
            view.setWantsLayer(true);
            if let Some(layer) = view.layer() {
                layer.setMasksToBounds(true);
                // SAFETY: a constant of the system.
                layer.setCornerCurve(unsafe { kCACornerCurveContinuous });
            }
            if let Some(ground) = panel.contentView() {
                ground.addSubview_positioned_relativeTo(&view, NSWindowOrderingMode::Below, Some(drawing));
            }
            (view, glass)
        });
        let [x, y, w, h] = glass.area;
        // What hangs from the edge of the screen has no corners there.
        let above = if glass.hanging { glass.radius * 2.0 } else { 0.0 };
        let area = CGRect::new(CGPoint::new(x, window.height - y - h), CGSize::new(w, h + above));
        if view.frame() != area {
            view.setFrame(area);
        }
        let rounder = new || before.radius != glass.radius;
        if let Some(layer) = view.layer().filter(|_| rounder) {
            layer.setCornerRadius(glass.radius as CGFloat);
        }
        *before = glass;
    }

    /// Asks for a call with every frame of the screen.
    pub fn start_frames(&mut self) {
        if self.link.is_some() {
            return;
        }
        // SAFETY: the view has this method. The link is ended before the view goes.
        unsafe {
            let link = self.view.displayLinkWithTarget_selector(&self.view, sel!(tick:));
            link.addToRunLoop_forMode(&NSRunLoop::mainRunLoop(), NSRunLoopCommonModes);
            self.link = Some(link);
        }
    }

    pub fn stop_frames(&mut self) {
        if let Some(link) = self.link.take() {
            link.invalidate();
        }
    }
}

impl Handle {
    /// Lets the person drop a shelf file somewhere else.
    pub fn drag_out(&self, path: &str) -> bool {
        let mtm = self.panel.mtm();
        let Some(event) = NSApplication::sharedApplication(mtm).currentEvent() else {
            return false;
        };
        let name = NSString::from_str(path);
        let url = NSURL::fileURLWithPath(&name);
        let item = NSDraggingItem::initWithPasteboardWriter(
            NSDraggingItem::alloc(),
            ProtocolObject::from_ref(&*url),
        );
        let icon = NSWorkspace::sharedWorkspace().iconForFile(&name);
        let p = event.locationInWindow();
        let area = NSRect::new(NSPoint::new(p.x - 24.0, p.y - 24.0), NSSize::new(48.0, 48.0));
        // SAFETY: a picture is what the item can show.
        unsafe { item.setDraggingFrame_contents(area, Some(&icon)) };
        let source = ProtocolObject::from_ref(&*self.view);
        self.view.beginDraggingSessionWithItems_event_source(
            &NSArray::from_retained_slice(&[item]),
            &event,
            source,
        );
        true
    }

    /// Takes the keyboard when somebody begins to write, and gives it back afterwards.
    pub fn set_writing(&self, writing: bool) {
        if WRITING.replace(writing) == writing {
            return;
        }
        if writing {
            self.panel.makeKeyWindow();
            self.panel.makeFirstResponder(Some(&self.view));
        } else if self.panel.isKeyWindow() {
            // Only a window that leaves gives the keyboard back to the app in front.
            self.panel.orderOut(None);
            self.panel.orderFrontRegardless();
        }
    }
}
