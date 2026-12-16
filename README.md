# Elite Pilot

Un mod pour **HighFleet** (version Steam 1.163) qui reprend le pilotage des vaisseaux alliés pendant les combats.

À la base, les alliés de HighFleet volent comme l'IA ennemie : ils encaissent beaucoup, se collent les uns aux autres et finissent souvent par exploser. Elite Pilot essaie de les faire voler comme un joueur attentif. Ils esquivent les obus au bon moment, cassent en travers des missiles, gardent leurs distances et surveillent la chauffe de leurs moteurs. Ils ne quittent le combat que quand ça devient vraiment nécessaire.

![Des alliés en combat](docs/esquives.webp)

*Quelques esquives en plein combat, sans lâcher la cible.*

Le comportement n'a pas été réglé au feeling. La plupart des règles viennent de mes propres parties : je comparais ma façon de piloter à celle des alliés à partir des logs du jeu, puis je corrigeais là où ils faisaient moins bien. Le fichier `README.txt` garde l'historique complet de chaque version, avec les chiffres qui ont motivé chaque changement.

## Ce que font les alliés

**Esquive des obus.** L'allié repère les canons ennemis qui le visent et sait à peu près quand ils vont tirer. Un peu avant le tir, il change de vitesse en travers de la ligne de visée, en général en inversant sa glissade. Il garde ce côté pendant toute la rafale. Ce qui fait esquiver, ce n'est pas d'aller vite, c'est de changer de trajectoire pendant que l'ennemi vise.

**Esquive des missiles.** Face à un missile verrouillé, il se met en travers de sa trajectoire, du côté libre, et ne change plus de côté dans les deux dernières secondes. Face à plusieurs missiles, il file en ligne droite en larguant ses leurres.

**Placement.** Il garde ses distances avec les autres alliés pour qu'une seule salve ne touche pas deux vaisseaux. Il évite de se retrouver entre deux ennemis, s'écarte des bords de l'arène, du sol et du plafond, et cherche les zones dégagées quand il est encerclé.

**Moteurs.** Le sprint (aller au-delà de la vitesse de croisière) et le boost sont dosés selon la température : au-delà d'un certain seuil il lève le pied, pour éviter qu'un moteur se bloque au pire moment.

**Tir.** Les canons tirent en rafales adaptées à la distance de la cible, pour ne pas vider le magasin de loin. Les 180 mm sont gardés pour les grosses cibles.

**Repli.** Sous un feu trop nourri, l'allié recule quelques secondes puis revient. Il ne quitte le combat que s'il est trop abîmé (moins de 70 % de ses pièces), s'il brûle sans extincteur, ou s'il n'a plus de caisse de munitions.

## Profils

Elite Pilot ajoute un nouveau bouton sur l'écran de préparation du combat, sous chaque carte de vaisseau allié. Il permet de choisir son profil :

- **Standard** : le vaisseau garde la distance de combat du jeu de base, avec toutes les améliorations de pilotage.
- **Artillerie** : le vaisseau se bat de plus loin, à la portée de ses armes, et reste hors de portée des ennemis autant que possible.

## Installation

Il faut d'abord le [Highfleet-Modloader de logdot](https://github.com/logdot/Highfleet-Modloader) et deux mods :

- **hf_ally**, qui fait combattre les vaisseaux alliés à vos côtés. Sans lui il n'y a pas d'alliés en combat, donc rien à piloter ;
- **hf_ai**. Elite Pilot refuse de démarrer sans lui.

1. Télécharger `hf_elite_pilot.dll` dans la page [Releases](https://github.com/Stereosourcil/elite-pilot/releases) (ou le compiler, voir plus bas) et le copier dans `<HighFleet>\Modloader\mods\`.
2. Copier `config\elite_pilot.json` dans `<HighFleet>\Modloader\config\`. S'il manque, le mod le crée tout seul au premier lancement.

Tout est fait par rétro-ingénierie de l'exécutable : le mod ne marche **que sur la version Steam 1.163**. Pensez à sauvegarder votre dossier `Saves` avant d'essayer.

## Réglages

Tout se règle dans `elite_pilot.json`. Les valeurs par défaut sont celles que j'utilise. Chaque réglage est expliqué dans `README.txt`, à la version où il est apparu. Quelques réglages expérimentaux sont coupés par défaut (ceux qui commencent par `shot_`) : ce sont des essais qui n'ont pas encore montré de gain.

Pour analyser vos propres combats, `debug_log` et `player_log` écrivent la trajectoire de chaque vaisseau, obus et missile dans le log du jeu. Le script `tools\rapport.py` en tire un résumé.

## Compiler

Il faut Rust (toolchain MSVC) sous Windows :

```
cargo build --release
```

La DLL se trouve ensuite dans `target\release\hf_elite_pilot.dll`.

## Dossier `tools`

Les scripts qui m'ont servi à régler le mod :

- `rapport.py` : le résumé d'un log de combat (dégâts, replis, obus et missiles reçus) ;
- `shells.py`, `missiles.py` : l'analyse détaillée des obus et des missiles, allié par allié ;
- `autotest.ps1`, `iterate.ps1` : enchaînent des combats de test automatiques (le vaisseau du joueur est piloté par l'IA) pour comparer deux versions sur des dizaines de batailles.

## Remerciements

Merci à logdot pour le modloader et l'API de mods, sans lesquels rien de tout ça n'existerait.

## Licence

Le code est sous licence MIT (voir `LICENSE`) : vous pouvez le reprendre, le modifier et le redistribuer, tant que la mention de copyright reste.
