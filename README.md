# Elite Pilots

A mod for **HighFleet** (Steam version 1.163) that takes over the flying of your allied ships in combat.

I made it to make the [highfleet-allies](https://github.com/mxtrnhf/highfleet-allies) mod playable in a campaign. Allies are only worth bringing along if they survive the fight, so the whole point is to make them smarter.

Out of the box, HighFleet's allies fly like the enemy AI: they soak up a lot of fire, bunch up together and usually end up blowing up. Elite Pilots tries to make them fly like a careful player. They dodge shells at the right moment, turn across incoming missiles, keep their distance and watch their engine temperature. They only leave the fight when they really have to.

![Allies in combat](docs/esquives.webp)

*A few dodges in the middle of a fight, without letting go of the target.*

None of this was tuned by feel. Most of the rules come from my own games: I compared the way I fly with the way the allies fly, using the game's logs, and fixed whatever they did worse. `README.txt` keeps the full history of every version (in French), with the numbers behind each change.

## What the allies do

**Dodging shells.** An ally spots the enemy guns aiming at it and knows roughly when they will fire. Just before the shot, it changes its speed across the line of fire, usually by reversing its slide, and holds that side for the whole burst. Speed alone doesn't make you dodge; changing your path while the enemy is aiming does.

**Dodging missiles.** Against a locked missile it turns across the missile's path, on the free side, and stops switching sides in the last two seconds. Against several missiles it flies in a straight line and drops flares.

**Positioning.** It keeps away from the other allies so a single salvo can't hit two ships. It avoids getting caught between two enemies, stays clear of the arena edges, the ground and the ceiling, and looks for open space when it's surrounded.

**Engines.** Sprinting (going past cruise speed) and boosting depend on engine temperature: past a certain point it eases off, so an engine doesn't lock up at the worst possible moment.

**Gunnery: Smartfire.** Allies aim like a player who corrects between shots: each shell is followed, and the next one is shifted to make up for where the last ones missed. Guns fire in volleys, with short bursts at long range so the magazine isn't emptied from too far away. At short and medium range they fire a few ranging shots, and once one lands they empty the magazine on the target. The 180 mm guns are saved for big targets.

![Smartfire](docs/smartfire.webp)

*Smartfire: volleys and aim correction.*

**Shooting down missiles.** When a Zenith missile comes after an ally, its 37 mm guns save their ammo, then fire short bursts at the missile once it gets close. Ships that only carry 37 mm guns also cover the others, as long as no friendly ship is in the line of fire.

![37 mm guns against Zenith missiles](docs/37mm.webp)

*37 mm guns firing in bursts at Zenith missiles.*

**Falling back.** Under too much fire, the ally backs off for a few seconds and then comes back. It only leaves the battle when it's too badly damaged (less than 70% of its parts left), when it's burning with no fire suppression left, or when it has no ammo box left.

## Profiles

Elite Pilots adds a new button to the pre-battle screen, above each allied ship's card. It sets that ship's profile:

- **Standard**: the ship keeps the base game's fighting distance, with all the piloting improvements.
- **Artillery**: the ship fights from further away, at the range of its guns, and stays out of the enemies' reach as much as it can.
- **Brawler**: the ship picks enemies with guns no bigger than its own, sticks to them and hits them where their armour is thinnest.

## Installation

You need [logdot's Highfleet-Modloader](https://github.com/logdot/Highfleet-Modloader) and two mods from the [highfleet-allies](https://github.com/mxtrnhf/highfleet-allies) project:

- **hf_ally**, which makes allied ships fight alongside you. Without it there are no allies in battle, so nothing to fly;
- **hf_ai** is recommended: all the tuning was done with it. Elite Pilots works without it, but the enemies then go back to the base game's AI.

Everything is done by reverse engineering the executable, so the mod **only works on Steam version 1.163**. Back up your `Saves` folder before trying it.

## Settings

Everything is set in `elite_pilots.json`. The defaults are the values I play with. Each setting is explained in `README.txt` (in French), under the version that added it. A few experimental settings are off by default (the ones starting with `shot_`): they are trials that haven't shown a gain yet.

To analyse your own battles, `debug_log` and `player_log` write the path of every ship, shell and missile to the game's log.

## Thanks

Thanks to logdot for the modloader and the mod API, without which none of this would exist, and to mxtrnhf for hf_ally and hf_ai, which Elite Pilots builds on.

## License

The code is under the MIT license (see `LICENSE`): you can reuse, modify and share it, as long as the copyright notice stays.
