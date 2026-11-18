/**
 * What the pet says, by personality. Friend is warm, Coach is strict,
 * Jester jokes first. "{name}" is the pet's name, "{n}" a number, "{app}" an
 * app. French falls back to English where a line is missing.
 */
import type { Trick } from "./Pet";

export type Persona = "friend" | "coach" | "jester";
export type Say =
  | "idle" | "pet" | "treat" | "nudge" | "distraction" | "focusStart" | "focusDone" | "waiting" | "agentDone"
  | "reminder" | "late" | "morning" | "netDown" | "netBack" | "weekly" | "limitStep" | "clean" | "learned" | Trick;

type Lines = Partial<Record<Say, Partial<Record<Persona, string[]>>>>;

const EN: Lines = {
  idle: {
    friend: ["I'm right here if you need me.", "Did you drink water today?", "You're doing great, you know.", "Nice day for some code."],
    coach: ["Pick a task. I'll time it.", "Idle hands. Focus 25?", "Small steps, every day."],
    jester: ["I've stared at this clock for an hour. Still a clock.", "Fun fact: I can't read. I just look smart.", "If I had thumbs I'd help you code. Badly.", "I'm not lazy, I'm in energy-saving mode."],
  },
  pet: {
    friend: ["Hehe, that tickles!", "You're my favourite human.", "More, please!"],
    coach: ["OK, one more pat. Then back to work."],
    jester: ["Again! Again! I'll allow it.", "Purr. Wait, am I a cat? Who am I?", "Achievement unlocked: head pats."],
  },
  treat: {
    friend: ["Crunchy! Thank you!", "Yum. Strawberry?"],
    coach: ["Earned it. Now earn yours: water."],
    jester: ["Nom nom. Five stars, would beg again.", "Is this organic? Doesn't matter. Mine."],
  },
  nudge: {
    friend: ["Stretch with me?", "A sip of water and a stretch?", "Your back says hi. It wants a break."],
    coach: ["{n} minutes straight. Stand up. Now.", "Break. Not later. Now.", "Eyes off the screen for 20 seconds. I'm counting."],
    jester: ["Your chair called. It needs a break from you.", "Stretch, or I start singing.", "Plot twist: breaks make you faster."],
  },
  distraction: {
    friend: ["{n} minutes on {app}. A few more, then back?", "Taking a breather? That's OK. Back soon?"],
    coach: ["{n} minutes on {app}. Close it. I'm watching.", "{app} again? We had a deal.", "Distraction detected. Back to work."],
    jester: ["Plot twist: the {app} video is the work. (It isn't.)", "{n} minutes of {app}. Your to-do list is crying.", "I'll pretend I didn't see that. Once."],
  },
  focusStart: {
    friend: ["Focus on. I'll keep things quiet."],
    coach: ["Deep work. Pop-ups muted. No YouTube."],
    jester: ["Shh. I'm being a very serious pet now."],
  },
  focusDone: {
    friend: ["Focus done! Proud of you.", "That was a good one. Break?"],
    coach: ["Session done. Break, then another."],
    jester: ["You focused! I napped. Teamwork."],
  },
  waiting: {
    friend: ["Psst! Claude needs your OK.", "Your agent is waiting for you."],
    coach: ["Claude is blocked on you. Answer it."],
    jester: ["Claude is patient. I am not. GO.", "HEY. HEY. Claude wants you. HEY."],
  },
  agentDone: {
    friend: ["Claude finished! Nice work.", "All done. High five!"],
    coach: ["Task done. Review it, then the next one."],
    jester: ["It compiled! Quick, nobody touch anything.", "Victory dance initiated."],
  },
  reminder: { friend: ["Don't forget this one!"], coach: ["You asked me to remind you. Do it now."], jester: ["Reminder delivered. Tip jar's on the left."] },
  late: {
    friend: ["It's late… bedtime soon?", "Tomorrow-you will thank you."],
    coach: ["After midnight. Save and shut down."],
    jester: ["I'm going to sleep. If you need me, don't."],
  },
  morning: {
    friend: ["Good morning! Ready?", "Morning! Let's make it a good one."],
    coach: ["Morning. Plan the day, then one focus block."],
    jester: ["Good morning! I already did nothing today. Your turn."],
  },
  netDown: { friend: ["Uh oh, no internet."], coach: ["Internet's down. Do offline work."], jester: ["The internet ran away. I didn't do it."] },
  netBack: { friend: ["We're back online!"], coach: ["Online again. Carry on."], jester: ["The internet came back. It missed us."] },
  weekly: { friend: ["Your week in review is ready!"], coach: ["Week done. Read the review."], jester: ["Week report: you, a legend. Me, a snack enthusiast."] },
  limitStep: {
    friend: ["Claude's weekly limit is at {n}%. Pace yourself."],
    coach: ["{n}% of Claude's week used. Batch your asks."],
    jester: ["{n}% of the week's Claude used. Rationing mode: activate."],
  },
  clean: { friend: ["Your C: drive is stuffed. Let me tidy up!"], coach: ["C: is almost full. Clean it."], jester: ["Found some digital dust bunnies. Not mine, I swear."] },
  learned: {
    friend: ["I'm learning your rhythm."],
    coach: ["I know your weak hour now."],
    jester: ["I've been studying you. For science."],
  },
  trip: { friend: ["Oops! I'm OK!"], coach: ["I'm fine. Moving on."], jester: ["I meant to do that.", "Gravity: 1, me: 0."] },
  sneeze: { friend: ["Achoo! Excuse me."], coach: ["Achoo. Dusty keyboard."], jester: ["Achoo! Allergic to bugs. The code kind."] },
  chase: { friend: ["Wheee!"], coach: ["Getting my steps in. You should too."], jester: ["Almost got my tail! Next time."] },
  peek: { friend: ["Peekaboo!"], coach: ["Just checking you're still working."], jester: ["You didn't see me. I'm a ninja now."] },
  dance: { friend: ["Happy dance!"], coach: ["Dance break: 10 seconds. Go."], jester: ["Behold my moves. Please clap."] },
  wink: { jester: ["😉 Our secret."], friend: ["Hi there."] },
  shades: { jester: ["Too cool for this desktop.", "Deal with it."], friend: ["Looking good, right?"] },
  bone: { jester: ["Fetch! …No? Fine, I'll fetch.", "Mine. My precious bone."] },
  blep: { jester: ["Blep."] },
  yawn: { friend: ["*yawn*"], jester: ["Is it nap o'clock yet?"] },
};

const FR: Lines = {
  idle: { friend: ["Je suis là si tu as besoin.", "Tu as bu de l'eau aujourd'hui ?"], coach: ["Choisis une tâche, je chronomètre."], jester: ["Je fixe cette horloge depuis une heure. C'est toujours une horloge."] },
  pet: { friend: ["Hihi, ça chatouille !"], jester: ["Encore ! Encore !"] },
  nudge: { friend: ["On s'étire ?"], coach: ["{n} minutes d'affilée. Debout. Maintenant."], jester: ["Ta chaise a appelé. Elle a besoin d'une pause."] },
  distraction: { friend: ["{n} min sur {app}. Encore un peu, puis on y retourne ?"], coach: ["{n} min sur {app}. Ferme-le. Je surveille."], jester: ["Rebondissement : la vidéo, c'est le travail. (Non.)"] },
  waiting: { friend: ["Psst ! Claude attend ton accord."], coach: ["Claude est bloqué. Réponds-lui."], jester: ["Claude est patient. Moi non."] },
  agentDone: { friend: ["Claude a fini ! Bravo."], jester: ["Ça compile ! Personne ne touche à rien."] },
  late: { friend: ["Il est tard… au lit bientôt ?"], coach: ["Minuit passé. Enregistre et éteins."] },
  limitStep: { friend: ["La limite hebdo de Claude est à {n} %."], coach: ["{n} % de la semaine de Claude utilisés."] },
  trip: { jester: ["Je l'ai fait exprès."] },
};

function pickFrom(list: string[] | undefined): string | null {
  return list?.length ? list[Math.floor(Math.random() * list.length)] : null;
}

/** A line for `what` in `persona`'s voice, or null when it has nothing to say. */
export function line(what: Say, persona: Persona, lang: string, vars: Record<string, string | number> = {}): string | null {
  const book = lang === "fr" ? FR : EN;
  const set = book[what] ?? EN[what];
  const text = pickFrom(set?.[persona]) ?? pickFrom(EN[what]?.[persona]) ?? pickFrom(set?.friend) ?? pickFrom(EN[what]?.friend) ?? pickFrom(EN[what]?.jester);
  if (!text) return null;
  return text.replace(/\{(\w+)\}/g, (_, k: string) => String(vars[k] ?? ""));
}
