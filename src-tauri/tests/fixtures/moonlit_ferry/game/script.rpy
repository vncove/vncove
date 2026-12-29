# Plays by itself. The environment says what to do:
#   FERRY_DO     what to do in order, separated by spaces: "save:1-1", "quick", "auto" or "load:1-1"
#   FERRY_SCENE  the label to play before a save
#   FERRY_LAMPS  what to put in the variable `lamps` before a save
#   FERRY_OUT    where to write one line for each load: slot, label, lamps, trail, questions asked

default lamps = 0
default trail = []

init python in ferry:
    import os
    from renpy.store import layout

    # Neither is part of a save.
    todo = [task for task in os.environ.get("FERRY_DO", "").split(" ") if task]
    seen = {"slot": None, "asked": 0}

    # Ren'Py asks before it opens a save that was signed on another device. This says yes.
    def say_yes(screen, prompt):
        seen["asked"] += 1
        return True

    layout.yesno_prompt = say_yes

    def report(label):
        store = renpy.store
        line = "\t".join([seen["slot"], label, str(store.lamps), "+".join(store.trail), str(seen["asked"])])
        with open(os.environ["FERRY_OUT"], "a") as out:
            out.write(line + "\n")
        seen["slot"], seen["asked"] = None, 0

    # A load comes back to the line that made the save, which passes its own label.
    def step(label):
        if seen["slot"] is not None:
            report(label)
        while todo:
            task, _, slot = todo.pop(0).partition(":")
            if task == "save":
                renpy.save(slot, "At the " + label)
            elif task == "quick":
                renpy.run(renpy.store.QuickSave())
            elif task == "auto":
                renpy.force_autosave(block=True)
            elif task == "load":
                seen["slot"] = slot
                renpy.load(slot)
            else:
                raise Exception("Unknown task " + task)
        renpy.quit()

label main_menu:
    return

label start:
    $ lamps = int(ferry.os.environ.get("FERRY_LAMPS", "0"))
    jump expression ferry.os.environ.get("FERRY_SCENE", "pier")

# A load goes back to the last checkpoint. In a real game, that is the line on the screen.
label pier:
    $ trail.append("pier")
    $ renpy.checkpoint()
    $ ferry.step("pier")
    return

label lighthouse:
    $ trail.append("lighthouse")
    $ renpy.checkpoint()
    $ ferry.step("lighthouse")
    return

label island:
    $ trail.append("island")
    $ renpy.checkpoint()
    $ ferry.step("island")
    return
