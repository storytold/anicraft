# Interactivity

Make a movie that stops, waits for a click and carries on: menus, quizzes, e-learning screens
and small games. You can do it without writing code, with the Actions panel, or with frame
scripts in a subset of ActionScript 3.0, and try it at once in Test Movie.

On a Mac, read **⌘** wherever this chapter says **Ctrl** (so **Ctrl+Enter** is **⌘↩**), and
**⌥** for **Alt**.

## How it fits together

* **Frame actions** run when the playhead enters a keyframe: stop here, go to a label, and so on.
* **Events** on a button or movie clip instance run when the viewer clicks it or points at it.
* **Instance names** let actions and scripts talk to a particular button, movie clip or text
  field.
* **Test Movie** plays it all live, in its own window.

Interactivity runs in Test Movie and in the HTML canvas export. Every other export (video, GIF,
PNG and so on) shows the timeline as you authored it, playing straight through.

## Naming instances

Actions and scripts find things by name, so name what you want to control.

1. Select a movie clip or button instance on the stage.
2. In **Properties › Instance**, type a name such as `play_btn` or `hero_mc`.

Names use letters, digits and `_`, and don't start with a digit. A button's own events work
without a name. Dynamic and input text fields take an instance name too (see
[Text](text.md)). To reach something inside a clip, join the names with dots: `hero.arm`.

## The Actions panel

Open it with **Window › Actions** (**F9**). It floats beside your work and edits live: every
change is one undo step. Keyframes with actions or a script show a small "a" on the timeline.

The panel is the **Scripts** tree on the left and the keyframe's code on the right: a short
location label (layer and frame, as `Actions:1`, with the scene when the movie has several, or
the symbol you are inside), a toolbar row, the code filling the rest of the panel, and a line and
column readout under it. What it shows follows the timeline and the tree: click a keyframe on the
timeline, or a row in the tree. There are no pickers to choose a timeline or a keyframe, and the
script language isn't set here: it is the document's, changed in **Properties › Document** or
in **Publish Settings**. In a narrow panel the tree sits above the code.

What a button or movie clip does on events is in **Properties**, not in this panel (see
[Events on a button or movie clip](#events-on-a-button-or-movie-clip)).

### Actions on a keyframe, without code

1. Click the frame on the timeline. It needs a keyframe: press **F7** for a blank keyframe or
   **F6** for a keyframe if there isn't one. Many people keep actions on a layer of their own
   called "Actions". Scripts, action lists and plug-in entries on any keyframe of the document
   are in the tree; to edit frames of a movie clip, enter it (double-click it, or choose its
   row in the tree).
2. In **Properties › Frame actions**, set **Runs** to **Action list**. The list editor opens
   there; the Actions panel shows what the keyframe runs, read-only, where the code would be.
   (**Plug-in entry** is offered too when a frame-script plug-in is installed; see
   [Plug-ins](plugins.md).)
3. Press **Add action**. Set **Runs** back to **Code** to write a script instead: the list is
   removed. Both switches are one undo step.
4. Pick the action and fill in its settings. Targets, frames, labels and scenes come from menus
   built from your document, so you rarely type anything.

| Action | What it does |
|---|---|
| **Stop** | Holds the playhead on this frame. |
| **Play** | Carries on playing. |
| **Go to and play** / **Go to and stop** | Jumps to a frame number or a label, in this scene or another. |
| **Next frame** / **Previous frame** | Steps one frame. |
| **Next scene** / **Previous scene** | Jumps to the start of the next or previous scene. |
| **Trace** | Writes a message to Test Movie's Output, handy for checking what ran. |
| **Set property** | Sets x, y, alpha, shown (visible), rotation or scale on an instance. |

Each action has a **Target**: this timeline, or a named instance. Use **Move up** and **Move
down** to change the order, and **Remove** to drop one.

Tip: go to **labels** rather than frame numbers. Name a keyframe in **Properties › Label**;
labels keep working when you add or move frames.

Graphic and button timelines, guide layers and layer folders don't run frame actions, and the
panel says so.

### Events on a button or movie clip

1. Select one button or movie clip instance on the stage. (A graphic can't have events; change
   its symbol's **Type** in Properties first.) An input text field has one event, **On change**.
2. In **Properties**, open the **Events** section.
3. Press **Add event** and choose one:

| Event | When it fires |
|---|---|
| **Click** | Pressed and released on it |
| **Press** | The pointer goes down on it |
| **Release** | The pointer comes up over it |
| **Pointer over** | The pointer moves onto it |
| **Pointer out** | The pointer leaves it |

A new event starts with **Play**, the action people want most. Add, reorder and remove actions
as on a keyframe. An event's actions run on the timeline the instance sits on, so "this" is the
main timeline.

The classic pattern is a **Stop** on a frame, and a button whose **Click** goes to the next part.

## Buttons

A button is a symbol with four special frames.

1. Draw the button, select it and choose **Modify › Convert to Symbol…** (**F8**). Set **Type**
   to **Button**.
2. Double-click the instance to edit it in place. The timeline names its frames **Up**, **Over**,
   **Down** and **Hit**.
3. Add keyframes (**F6**) on Over and Down and change the artwork for each state.
4. On **Hit**, draw the area that should answer the pointer. It is never seen in the movie;
   while you edit the button, the stage draws it translucent over the other states.

If the button has no Hit frame, it answers where its Up artwork is. Put a sound on the Over or
Down frame to hear it as the pointer goes over or presses (see
[Images and sound](images-and-sound.md#sounds-inside-symbols-and-buttons)).

## Test Movie

Choose **Control › Test Movie** (**Ctrl+Enter**, **⌘↩** on macOS). The movie plays from the
first frame at its frame rate, with buttons, actions, scripts and sound, in a window of its own
sized to the stage.

![Test Movie playing an interactive menu, with the Output panel below](images/test-movie.png)

* At the top: **Restart** (or **Ctrl+Enter** again), **Pause** and **Play**, and **Step one
  frame** while paused. Next to them, the scene, the frame number and whether the movie is
  playing or stopped.
* **Show hit areas** draws where every button answers the pointer.
* **Output**, below the movie, shows Trace messages and anything that couldn't run. Its first
  lines say which scripts run and which don't, and why.
* The keyboard goes to the movie when the window opens or when you click the movie, and the bar
  says so when the movie listens for keys. Shortcuts with **Ctrl** or **Alt** still reach the
  editor.
* **Esc** or **Ctrl+W** closes the window.

Test Movie plays a copy of your document made when it opened. Your stage, playhead and undo
history stay as they were, and **Restart** picks up your latest changes. The window opens where
you left it last time (on Wayland, the desktop decides where it goes).

To keep Test Movie inside the editor instead, turn off **Preferences › Test Movie › Play Test
Movie in a window of its own**. In the web version, and wherever the system can't open another
window, it floats inside the editor and says why.

## Frame scripts in ActionScript 3.0

Animate documents often carry ActionScript on their frames, and you can write your own. Select
a keyframe and type in the Actions panel: an empty keyframe shows the editor, and the first line
you type keeps the script. The editor has line numbers and colours the code, and edits live; a
burst of typing undoes in one step. Typing `(` `[` `{` or a quote inserts the closing character
after the caret, and typing that closer again moves past it. Return keeps the line's indent;
between `{` and `}` it opens an indented line and leaves the closing brace on the line below.
Tab indents the selected lines, or inserts spaces when the caret is on one line, and Shift+Tab
outdents. **Edit › Indent Lines**, **Outdent Lines**, **Toggle Comment** and **Duplicate Line**
do the same (`script.indent`, `script.outdent`, `script.toggle_comment`, `script.duplicate_line`),
and each of those is its own undo step. Toggle Comment puts `//` at the start of the line.
Escape leaves the editor, so the next Tab can move to another control. Text you paste is
inserted as it is. Under the editor, **Line 3 of 20, Col 7** says where the caret is.

The script language belongs to the whole document, as in Animate: every script in it is
ActionScript 3.0, or every one is ActionScript 1.0 & 2.0. Change it in **Properties › Document**
or **Publish Settings** (**Script language**), not here. An imported Animate document keeps the
language its publish settings name, even if it has no scripts yet, and scripts pasted from
another document take this document's language.

Beside the editor, the **Scripts** tree lists every keyframe in the document that holds a script,
an action list or a plug-in entry (a row says which when it isn't code):
each scene in order, then a **Symbols** group with a sub-group for each symbol that has scripts,
whether or not it is placed on a stage. A row reads layer, frame number and the frame's label if it
has one; layers run top of the stack first, then frames ascending. Rows appear and go as you type or
clear scripts and as you rename layers, labels and scenes. Choose a row, by click or with **Enter**,
to open that scene or enter that symbol, move the playhead, select the frame and show the script
in the editor. The highlighted row follows the timeline when you move by other means. With the
keyboard, **Tab** enters the tree on one row; **Up** and **Down** move between rows, **Left** and
**Right** fold and unfold a group (or go to the group, or into it), **Enter** shows the script and
moves into the editor, and **Alt+F9** moves the keyboard between the tree and the editor. In a narrow panel the tree
sits above the editor. The same places are listed by `script.list` and reached by `find.goto`
from the CLI and MCP.

### Insert an instance path

Above the code, **Insert Instance Path** opens a window of the named movie clips and buttons this timeline can reach, including instances nested inside a named movie clip. **Relative** is a path from this timeline, such as `ball_mc.wheel_mc`. **Absolute** starts at the main timeline, such as `root.ball_mc.wheel_mc`. Click a row, or press **Enter**, and that path is written at the caret. A selection is replaced. It is one undo step. The arrow keys move through the list, and **Esc** closes the window and returns to the editor. On a keyframe that has no script yet, inserting a path keeps one, the same as typing the first line. `script.insert_instance_path` lists the same tree for scripts and assistants; writing the text is `script.set`.

### Keeping scripts open

Above the editor, the first tab, **Following frame**, always shows the script at the timeline's
selection. Press **Pin** (**Ctrl+Shift+=**) to keep the current script open: it gets a tab of its
own, named with the scene or symbol, layer and frame it lives in, and it stays on that keyframe
while you move the playhead, pick another layer, or enter and leave a symbol. Pin several to work
between them; pinning a script that is already pinned brings its tab forward instead of adding a
second one. Each tab keeps its own caret and scroll, so going back to a tab puts you where you
were typing.

Press **Unpin** on a tab, or **Pin** while its tab is in front, to close it; **Unpin All** closes
every pinned tab (**Ctrl+Shift+-** unpins the one in front). Edits in a pinned tab save to that
tab's keyframe, not to the frame selected on the timeline. If a pinned script's keyframe, layer,
scene or symbol is deleted, the tab says so and can be closed; if the keyframe is changed to an
action list or a plug-in entry, the tab shows what it runs instead of code. Pinning is view state:
it is not saved in the document and is not an undo step.

```actionscript
stop();
var score:int = 0;

play_btn.addEventListener(MouseEvent.CLICK, onPlay);

function onPlay(e:MouseEvent):void {
    score += 1;
    score_txt.text = "Score: " + score;
    gotoAndPlay("intro");
}
```

Above the code, the panel says either **Runs in Test Movie and the HTML canvas export**, or
**Doesn't run** with each problem, its line and its column. Click a problem to put the cursor
there; lines with problems are marked by their numbers.

### Finding and replacing in the open script

With the keyboard in the code, **Cmd/Ctrl+F** opens a find bar above the editor; **Edit › Find
in Script** does the same from the menu. Type what to find: every match is highlighted in the
code as you type, the current one is set apart, and the bar says `Match 2 of 5` (or `No
matches`). **Next** and **Previous** move between the matches and wrap round at the ends; Enter
in the Find field is the same as Next.

**Match case**, **Whole word** and **Regular expression** narrow or widen the search. A pattern
runs in linear time and is size-limited, so no pattern can hang the editor, and one that isn't a
pattern is reported in the bar rather than finding nothing.

**Replace mode** adds the replacement field. **Replace** changes the current match and moves on
to the next match; **Replace All** changes every match in the script in one undo step, and the
bar and status bar say how many changed. With a regular expression, `$1` and `${name}` put back
a group; without one, the replacement is inserted as written. A replacement that would make the
script pass the size limit is refused whole, and a script left blank is cleared.

**Find in Scripts** in the bar opens the window that searches every script (below). **Escape**
closes the bar and puts the keyboard back in the code.

### Finding text in every script

**Edit › Find in Scripts** opens a window that searches the text of every frame script in the
document: each scene, then each symbol in the Library, whether or not the symbol is on a stage.
Action lists and plug-in entries are not included. Type what to find and choose **Find All**.
**Match case** and **Whole word** narrow the list. Each result names the scene or symbol, the
layer, the frame and the line. Choose a result to open that scene or symbol, move to the
keyframe and show the script in the Actions panel.

**Replace** is the text that takes the place of each match, and it is inserted as written.
**Replace All** changes every match in one step. The status bar says how many changed, and one
undo puts them all back. A script that would grow past the size limit is left as it is. Leave
**Replace** empty to delete the matches; a script that becomes blank is removed.

This window does not take regular expressions, remember earlier searches, stop a long search,
or step through matches one at a time. For text outside scripts, and for those, use
**Edit › Find and Replace**.

### What runs

* **Timeline control**: `stop()`, `play()`, `gotoAndPlay` and `gotoAndStop` by frame or label
  (and scene), `nextFrame()`, `prevFrame()`, `nextScene()`, `prevScene()`, on this timeline or on
  named instances (`hero_mc.gotoAndStop("run")`, `MovieClip(parent).play()`).
* **Variables** typed `Number`, `int`, `uint`, `Boolean` or `String`, or untyped. A variable
  belongs to its timeline, so every frame script of that timeline shares it, as in Animate.
* **Expressions**: arithmetic, comparisons, logic, joining text, `Math.min`, `max`, `abs`,
  `floor`, `ceil`, `round` and `random`, `Math.PI`, and casts such as `int(…)` and `String(…)`.
* **Decisions and loops**: `if`/`else`, `for`, `while`, `do … while`, `break` and `continue`.
* **Functions** with parameters and results, callable from any frame of the same timeline.
* **Properties**: set and read `x`, `y`, `alpha`, `visible`, `rotation`, `scaleX` and `scaleY`;
  read `name`, `mouseX`, `mouseY`, `currentFrame`, `totalFrames` and `currentLabel`.
* **Listeners**: mouse events on buttons and movie clips (`CLICK`, `MOUSE_DOWN`, `MOUSE_UP`,
  `ROLL_OVER`, `ROLL_OUT`), `Event.ENTER_FRAME`, and `KeyboardEvent.KEY_DOWN` and `KEY_UP` on
  the stage with `e.keyCode` and the `Keyboard` constants; `removeEventListener`;
  `e.target` and `e.currentTarget`.
* **Text fields**: set and read `.text` and `.htmlText` (formatted text), use `appendText(…)`,
  read `.length`, set `.maxChars` and `.restrict`, and listen for `Event.CHANGE` on input text
  fields. See [Text](text.md#formatted-text-from-a-script).
* `trace(…)`, which writes to Output.

Keys and frames, for a small game:

```actionscript
stage.addEventListener(KeyboardEvent.KEY_DOWN, onKey);
addEventListener(Event.ENTER_FRAME, onTick);

function onKey(e:KeyboardEvent):void {
    if (e.keyCode == Keyboard.RIGHT) {
        hero_mc.x += 10;
    }
}

function onTick(e:Event):void {
    wheel_mc.rotation += 5;
}
```

`Math.random()` gives new numbers each time you start Test Movie.

### What doesn't run yet

* `switch`, `for in` and `for each`, arrays, objects and `new`, string methods, bitwise
  operators, `try`/`throw`, closures and functions inside functions.
* Event bubbling, mouse listeners on the stage, and event fields such as `stageX` and
  `charCode`.
* `getChildByName`, stage properties, sound and timers from scripts.
* Text field events other than `Event.CHANGE`, and text formatting from scripts other than
  `htmlText`.
* ActionScript 1.0 and 2.0, and scripts attached to instances in older documents.
* `navigateToURL` and other calls that reach outside the movie are ignored and noted in Output.

### How scripts fail safely

A script runs whole or not at all: if any part of it is outside the subset, none of it runs,
and the Actions panel and Test Movie's Output say why. Scripts that don't run are still kept
exactly as written, so nothing is lost and they go back out with your document.

While the movie plays, an endless loop or an error (such as an instance that isn't there) stops
only that script, with a line in Output; what it did before stays done and the movie plays on.

## In the HTML canvas export

**File › Export › Export HTML Canvas…** writes a web page that runs the same actions, events and
scripts as Test Movie, keyboard included, and plays button sounds. Input text fields become real
text boxes in the browser. See [Exporting and Publish](exporting-and-publish.md).

## Frame-script plug-ins

A keyframe's **Type** can also be **Plug-in**: a sandboxed plug-in runs each time the playhead
enters the keyframe, reads where the movie is and sends actions back. It can't change your
document. See [Plug-ins](plugins.md).

## Not yet

* Full-screen Test Movie, zooming in its window, and remembering its size.
* Masks taken into account when testing what the pointer is over.
