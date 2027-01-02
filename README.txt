Elite Pilots (hf_elite_pilots) 1.38.97 - comportements des alliés IA pour HighFleet (Steam 1.163)
==========================================================================

Nécessite hf_ally (sans lui il n'y a pas d'alliés en combat) ; ne touche pas
à ses points d'accroche. hf_ai est recommandé (tout le réglage a été fait
avec lui) mais pas obligatoire depuis 1.28.4 ; avec "require_hf_ai": true,
le jeu se ferme avec un message s'il n'est pas chargé.

Profils (choisis vaisseau par vaisseau) :
  - Standard   : comportement d'origine, sauf le repli (voir plus bas) :
                 sous la même pression ou les mêmes dégâts, il se replie
                 lui aussi, puis reprend son comportement d'origine.
  - Artillerie : l'allié garde ses distances avec sa cible
                 (artillery_reach_factor x portée des armes, au lieu de 0.35,
                 jusqu'à artillery_max_distance). Jamais plus près que le jeu de base.
                 Il s'écarte aussi de TOUS les ennemis à moins de
                 artillery_keep_away unités, pas seulement de sa cible
                 et hors de la portée des armes de chaque ennemi
                 (près du sol, cette poussée ne l'envoie jamais vers le bas).
                 Il esquive : il glisse hors de la ligne de visée des ennemis qui
                 le pointent, et fait un pas de côté (vers le haut) face aux
                 missiles guidés verrouillés sur lui.
                 Il est prudent selon la PRESSION qu'il subit : nombre d'ennemis
                 qui le visent + 2 x missiles verrouillés sur lui + dégâts subis
                 (1 pour chaque 2 % de pièces perdus par seconde), retenue sur
                 environ 3 s. Plus elle monte, plus il garde ses distances ; à
                 2.5 ou plus il se replie (distance maximale, tout ennemi à moins
                 de 3000 unités le repousse) pendant au moins 8 s, et jusqu'à ce
                 qu'elle retombe sous la moitié. Les pièces perdues jouent aussi, mais peu (un vaisseau
                 est souvent détruit en gardant la plupart de ses pièces).
                 Hors repli, la prudence ne l'éloigne jamais au-delà de 85 % de
                 la portée de ses propres armes : il peut toujours riposter.
hf_ai continue d'appliquer ses esquives et l'évitement des missiles.

Choix du profil : écran de planification du combat (combat planning).
  Au-dessus de chaque carte de vaisseau allié, un bouton
  à cliquer passe de Standard à Artillerie, puis à Bagarreur.
  Image du bouton : un bouclier = Standard, un réticule = Artillerie, deux épées = Bagarreur
  (fichier Media\Elite_Pilots\artillery.png ; modifiable avec
  sprite_standard / sprite_artillery / sprite_artillery_file).
  Le choix est gardé pour ce vaisseau pendant toute la session de jeu.

Compilation (Windows) :
  cargo build --release --target x86_64-pc-windows-msvc
  -> target\x86_64-pc-windows-msvc\release\hf_behavior.dll

Installation :
  - hf_behavior.dll      -> <HighFleet>\Modloader\mods\
  - config\behavior.json -> <HighFleet>\Modloader\config\  (créé automatiquement sinon)

behavior.json :
  enabled                 true/false
  default_profile         "standard", "artillerie" ou "bagarreur" (vaisseaux jamais cliqués)
  artillery_reach_factor  0.35..3.0 (défaut 0.8)
  artillery_max_distance  100..10000 (défaut 2500)
  artillery_keep_away     0..5000 (défaut 900) : rayon dans lequel les ennemis
                          repoussent l'artilleur ; 0 = désactivé
  artillery_keep_away_weight 0..20 (défaut 2) : force de cette poussée face au
                          pilotage d'origine (1 = autant que tout le reste)
  artillery_enemy_reach_margin 0..2 (défaut 0.6) : rester hors de
                          portée ennemie x ce facteur ; 0 = ignorer leur portée
  artillery_dodge_weight  0..20 (défaut 2) : force de l'esquive des lignes de visée
  artillery_dodge_range   (défaut 2500) : distance de visée prise en compte
  artillery_dodge_tolerance (défaut 250) : largeur de la ligne de visée
  artillery_missile_weight 0..20 (défaut 5) : force de l'esquive des missiles
                          accrochés (tous les alliés si standard_dodge). Le
                          vaisseau casse en travers de la trajectoire du missile,
                          du côté où il est déjà, faiblement au début puis à
                          fond dans les 2 dernières secondes avant l'impact ;
                          jamais vers le sol ni vers le plafond. Avec plusieurs
                          missiles (0.42), celui qui arrive le plus tôt décide
                          de l'écart, les autres ne comptent que pour 30 % (une
                          salve venue de plusieurs côtés s'annulait en une
                          dérive molle). Si l'écart mène vers le groupe ennemi
                          alors que le missile arrive encore à peu près droit
                          sur lui, il prend l'autre côté de sa trajectoire
                          (AWAY dans le log), sauf si ce côté le ferait monter
                          alors qu'il est déjà au-dessus de y -1300, ou
                          descendre alors qu'il est déjà sous y -800 (0.44)
  artillery_missile_range (défaut 1500) : distance de réaction aux missiles
  artillery_caution       0..5 (défaut 0.75) : prudence supplémentaire selon les dégâts
  artillery_retreat_health 0..1 (défaut 0.25) : seuil de repli ; 0 = jamais
  artillery_pressure_gain 0..5 (défaut 1) : prudence due à la pression ; 0 = off
  artillery_pressure_memory 0.1..30 (défaut 3) : secondes de mémoire de la pression
  artillery_retreat_pressure 0..50 (défaut 2.5) : pression de repli ; 0 = jamais
  artillery_damage_pressure 0..20 (défaut 1) : poids des dégâts subis dans la
                          pression ; 0 = les ignorer
  artillery_retreat_min_seconds 0..120 (défaut 8) : durée minimale d'un repli
                          Un repli dû à la seule pression (sans dégâts) s'arrête
                          au bout de 8 s si l'allié n'a perdu aucune pièce, et
                          la pression seule ne peut pas en relancer un pendant
                          10 s, sauf s'il perd des pièces (0.44).
                          0.70 : ce retour au combat sans dégâts attend
                          qu'aucun missile ne soit plus verrouillé sur l'allié
                          et que sa pression soit sous 2 fois le seuil de repli
                          (un allié était revenu au combat à 9,6 avec trois
                          missiles sur lui, parce que ses esquives marchaient).
                          Sinon il reste en repli jusqu'à la fin normale.
  standard_retreat        true/false (défaut true) : le repli s'applique aussi
                          aux vaisseaux en Standard
  standard_dodge          true/false (défaut true) : les vaisseaux en Standard
                          esquivent eux aussi en permanence (lignes de visée,
                          missiles, obus) ; leur distance de combat reste celle
                          du jeu hors repli
  shell_dodge_weight 0..20 (défaut 4) : force du pas de côté face aux obus et
                          roquettes ennemis qui vont toucher ; 0 = désactivé
  shell_dodge_horizon 0..5 (défaut 2.5, 1.8 avant 0.65) : combien de secondes
                          à l'avance un impact est prédit (trajectoire en
                          ligne droite)
  shell_dodge_margin 0..1000 (défaut 150 depuis 1.38.10, 80 avant) : marge ajoutée au rayon du vaisseau
                          (tout le rayon depuis 0.65, la moitié avant) pour
                          décider qu'un obus va toucher
  shell_pressure 0..10    (défaut 0.5) : pression ajoutée par obus entrant
  below_target_weight, below_target_offset : supprimés en 1.14.2 (la poussée
                          pour rester sous les ennemis, BELOW, remplacée par
                          UNDER). Ignorés s'ils sont encore dans behavior.json ;
                          le log de démarrage le dit.
  retreat_regroup_weight 0..10 (défaut 4) : pendant un repli, force avec laquelle
                          le vaisseau rejoint le vaisseau du joueur (ou, s'il
                          n'est plus là, l'allié le plus proche) au lieu de
                          seulement fuir les ennemis ; 0 = repli comme avant
  retreat_regroup_distance 0..3000 (défaut 600) : distance à partir de laquelle
                          il considère être assez près
  flank_weight 0..10      (défaut 4) : chaque allié IA (tous profils) évite de
                          se retrouver entre deux ennemis : s'il en a de part et
                          d'autre, il sort de la ligne qui les relie pour les
                          avoir tous du même côté et n'en affronter qu'un à la
                          fois. Dès qu'il est nettement entre eux, la poussée
                          vaut au moins la moitié de ce réglage, même s'ils
                          sont loin. Il sort toujours du côté où il se trouve,
                          mais jamais vers le sol : la partie de la poussée
                          qui descend s'affaiblit sous y -900 et disparaît à
                          y -400 (il sort alors seulement sur le côté).
                          Le log affiche cette poussée (flank push).
                          Encerclé (0.50) : avec au moins 3 ennemis à moins de
                          1800 unités et 2 paires qui l'encadrent, il ne combine
                          plus les sorties paire par paire (elles se
                          contredisaient) : il part dans la direction la plus
                          éloignée de tous les ennemis (le plus grand angle
                          vide autour de lui), jamais vers le sol (sous y -600)
                          ni le plafond (au-dessus de y -1600). L'esquive d'un
                          missile se fait alors de ce côté. Log : « GAP dx dy ».
                          Depuis 0.51, quand il est encerclé, cette sortie
                          passe avant tout : pas de point d'espace libre ni
                          de traversée (une traversée en cours est annulée),
                          pas de redirection de l'esquive vers la zone de
                          manœuvre (DODGE>ROOM), et boost d'urgence si un
                          missile arrive dans moins de 3 s.
                          0 = désactivé
  flank_range 0..6000     (défaut 2500) : distance jusqu'à laquelle un ennemi
                          compte pour cette règle
  crowd_weight 0..10      (défaut 3) : chaque allié IA évite d'être proche de
                          plusieurs ennemis à la fois : s'il y en a plus d'un
                          à moins de crowd_range, il s'éloigne de tous sauf du
                          plus proche ; 0 = désactivé
  crowd_range 0..6000     (défaut 1200) : distance en dessous de laquelle un
                          ennemi compte comme « proche »
  (repli)                 pendant un repli, la fuite loin des ennemis ne pousse
                          plus l'allié contre le plafond, le sol ou un bord :
                          à moins de 300 unités, elle glisse le long de la
                          paroi, vers le côté le plus dégagé (« SLIDE » dans
                          le log). Coincé dans un coin (bord + sol ou plafond),
                          il s'échappe à la verticale : vers le haut depuis un
                          coin bas, vers le milieu depuis un coin haut
                          (« CORNER »). Contre un bord gauche ou droit, toute
                          la fuite part le long du mur, à l'opposé du groupe
                          en hauteur (vers le haut si les ennemis sont plus
                          bas, vers le bas s'ils sont plus haut), et « espace
                          libre » ne vise plus un point situé derrière le
                          groupe. Pas de réglage.
  leave_battle_health 0..0.95 (défaut 0.7) : sous cette part de ses pièces
                          (0.7 = 70 %), l'allié IA quitte la bataille : il vole
                          vers le bord et revient dans la flotte s'il survit
                          (même ordre que la touche F8 de hf_ally). Pendant la
                          sortie, il ne garde que les esquives d'urgence et
                          l'altitude minimale (« LEAVING » dans le log). Son
                          rôle est remis à l'écran de préparation. 0 = jamais.
  leave_on_fire_without_fss (défaut true) : l'allié IA quitte aussi la bataille
                          quand il est en feu et qu'il n'a plus de système
                          anti-incendie (FSS) disponible. Le log affiche
                          « FIRE (fss N) » quand il brûle.
  fire_suppression (défaut true, 0.99) : l'allié IA utilise une charge
                          d'extincteur (comme ta touche FSS). DEPUIS 1.12.0 :
                          seulement pour un réservoir de carburant en feu à 30 u
                          ou moins d'un module chargé (voir 1.12.0). Avant, quand
                          il brûlait et que :
                          - son moteur le plus chaud dépasse 500° (poussée
                            coupée par le feu) ;
                          - ou un missile verrouillé sur lui arrive dans moins
                            de 5 s ;
                          - ou le feu dure depuis 1,5 s.
                          Jamais la dernière charge (1.0) : en 0.99, un allié
                          l'avait utilisée, a repris feu 2 min plus tard sans
                          charge et a quitté la bataille avec 92 % de ses
                          pièces. Un vaisseau qui n'a qu'une charge n'utilise
                          donc jamais ce réflexe.
                          Au plus une charge toutes les 3 s. L'extincteur remet
                          les pièces proches de chaque module à 100° et leur
                          rend la poussée tout de suite. Avant, l'IA du jeu
                          n'éteignait qu'avec plus de 20 % des pièces en feu,
                          et après 3 s : sur 149 feux d'alliés (logs du 27 et
                          28/11), 144 se sont éteints seuls avec des charges
                          inutilisées ; en feu, les moteurs dépassaient 500°
                          66 % du temps (5 % sinon). Les règles de retraite ne
                          changent pas : sans charge et en feu, l'allié part
                          toujours. Le log écrit une ligne « FSS » à chaque
                          charge (pourquoi, charges restantes, température,
                          missile, durée du feu).
  (coins)                 en permanence, l'allié IA est repoussé hors des coins
                          de l'arène (au-delà de x ±1000 et sous y -450 ou
                          au-dessus de y -1550) : poussée en diagonale vers le
                          centre et vers le haut (coin bas) ou le bas (coin
                          haut), poids 4 à pleine force 250 unités plus loin
                          (« NOOK » dans le log). Pas de réglage.
  low_altitude_weight 0..10 (défaut 4) : altitude minimale. Dès que l'allié IA
                          descend sous y -150, il est poussé vers le haut, à
                          pleine force 300 unités plus bas (le sol n'est pas à
                          la même hauteur sur toutes les cartes ; voler bas
                          empêche d'esquiver vers le bas). Les esquives d'urgence
                          gardent la priorité. Le log affiche « LOW ». 0 = off
  open_space_weight 0..10 (défaut 3) : espace libre. Quand au moins 2 ennemis
                          sont à moins de 1800 unités, pendant un repli ou près
                          d'un bord (|x| > 850, y > -500 ou y < -1500), l'allié
                          IA choisit le point de l'arène le plus loin de
                          l'ennemi le plus proche (grille x -1000..1000,
                          y -650..-1450, hors des coins) et s'y dirige, au lieu
                          de fuir tout droit dans un mur. Un point dont le
                          chemin direct passe à moins de 600 unités d'un ennemi
                          est pénalisé (contourner le groupe plutôt que le
                          traverser). Rien s'il a déjà presque autant de place
                          là où il est. Pendant un repli avec ce point, la
                          fuite directe compte moitié. Le log affiche
                          « OPEN x y » et la position moyenne des ennemis
                          (enemies around x y). Un point à moins de 600 unités
                          d'un autre navire allié, ou du point déjà choisi par
                          un autre allié, est pénalisé : deux alliés partent
                          vers deux zones différentes. 0 = off
                          Traversée (0.46) : un point à plus de 800 unités est
                          suivi jusqu'au bout (« CROSS »), même une fois sorti
                          de la zone de bord ou du repli, poussée x1,5 et sans
                          redescendre sous les ennemis en route. Elle s'arrête
                          à 300 unités du point, après 12 s, ou si un ennemi
                          passe à moins de 400 unités du trajet. Près d'un
                          bord sans point choisi, le log dit pourquoi :
                          « OPEN none (best x y, gain g < 200) » ou
                          « OPEN none (n foes within 1800) ».
                          Depuis 0.47 : une traversée doit changer de côté
                          (plus de 800 unités en x ; monter le long de son
                          mur n'en est plus une). Si le chemin direct vers
                          l'autre côté (x ∓1000, y -1250) passe près des
                          ennemis, l'allié passe par un point 450 unités
                          au-dessus de l'ennemi le plus haut, au-dessus du
                          groupe (au plus haut y -1300), et que les deux
                          tronçons restent à 400 unités de chaque ennemi
                          (« CROSS VIA x y »). Sinon il reste de son côté.
                          Depuis 0.48 : seuls les ennemis qui tirent sur
                          l'allié (leur cible, ou leur visée sur lui) imposent
                          ces distances (600 pour choisir le point, 400 pour
                          continuer la traversée). Les autres, et ceux qui
                          rechargent, ne demandent que 200 unités (pas de
                          collision) : il passe entre eux sans hésiter.
                          Poussée de traversée x2.
                          Depuis 0.49 : la hauteur compte. Un point (ou la
                          position actuelle) à plus de 350 unités au-dessus de
                          la hauteur moyenne des ennemis perd 1 point par unité
                          en plus : avec des ennemis bas, il ne vise plus
                          toujours la rangée du haut (y -1250). La traversée
                          vise le meilleur point de l'autre côté selon ce même
                          calcul ; le passage au-dessus du groupe n'est qu'un
                          point de passage.
  L'overlay affiche aussi la position de l'allié dans l'arène (x, y) sur sa
  première ligne (0.47).
  Le log (0.52) finit par « top » : les 3 poussées les plus fortes de ce mod
  (nom, force, direction x y), puis « steer stock … -> final … » : la direction
  voulue par l'IA du jeu avant ce mod et celle qui en sort (y négatif = vers
  le haut). DODGE = esquives de missiles et d'obus ; GAP = sortie d'encerclement.
  Garde haute (0.53, pas de réglage) : au-dessus de y -1300, s'éloigner des
                          ennemis (keep-away, fuite du repli, distance de
                          l'Artillerie gardée par le jeu quand les ennemis sont
                          plus bas) ne le fait plus monter : cette part vers le
                          haut devient un déplacement sur le côté (pleinement
                          à partir de y -1500). Le log affiche « HIGH ».
                          Le plafond repousse dès y -1650 (au lieu de -1750),
                          deux fois plus fort à pleine force.
  Anticipation de la montée (0.61, pas de réglage) : un vaisseau lourd répond
                          avec environ 2 s de retard en vertical. Quand l'allié
                          monte, la garde haute et le plafond regardent où il
                          sera dans 1,5 s (hauteur + vitesse verticale x 1,5)
                          au lieu d'où il est : il freine avant de dépasser.
                          Le log affiche « CLIMB v>y » (vitesse verticale,
                          hauteur prévue). Aucun point d'espace libre ni point
                          de passage au-dessus du groupe n'est plus choisi
                          au-dessus de y -1300 (avant : jusqu'à -1450 et -1650 ;
                          un allié passé par y -1647 était monté jusqu'à
                          -1945). Le point de passage est abaissé à -1300 si
                          besoin, s'il reste dégagé.
  Garde des murs (0.54, pas de réglage) : à moins de 1100 unités d'un bord
                          latéral, la part de la fuite qui pousse vers ce bord
                          diminue (nulle à 600 unités ; 1000 et 300 avant 0.65) et part vers le haut ou
                          le bas, à l'opposé de la hauteur du groupe. La fuite
                          sur le côté (SIDEWAYS) change de côté sous 400
                          unités de place (0.56 : 1000 en 0.54 l'envoyait sous
                          le groupe ennemi). Le log affiche « WALL ».
  Traversée d'abord (0.54) : pendant une traversée (CROSS), la partie de la
                          fuite qui pousse à l'opposé est retirée ; les deux ne
                          s'annulent plus.
  Missile d'abord (0.55) : quand un missile verrouillé sur lui est à moins
                          de 2 s, la fuite tombe à 25 % de sa force et
                          l'esquive décide : il casse sa trajectoire au lieu
                          de se laisser rattraper. Le log affiche
                          « MISSILE>FLIGHT ». Le boost d'esquive part à moins
                          de 1,5 s de l'impact (avant : 1,2 s).
  Engagement (0.56) : sans menace (pression < 1, ni missile ni obus) et sans
                          ennemi à 90 % de sa portée, l'allié laisse l'IA du
                          jeu se rapprocher : pas de point d'espace libre, pas
                          de traversée, pas de poussée « un ennemi à la fois ».
                          Le log affiche « ENGAGE ». Passer sous l'ennemi est
                          une attaque : en ENGAGE, la poussée « sous la cible »
                          part en diagonale vers l'ennemi le plus proche (0.57)
                          au lieu de descendre d'abord à la verticale.
  Missiles perdus (0.58) : un missile ennemi verrouillé sur un autre vaisseau
                          (le tien par exemple) dont la trajectoire passe à
                          moins de ~150 unités de l'allié dans les 2 s est
                          esquivé comme un missile verrouillé sur lui. Le log
                          affiche « STRAY n ». Chaque nouveau type de
                          projectile ennemi rapide qui n'est pas un missile est
                          noté une fois dans le log (« enemy projectile
                          category … ») pour identifier les roquettes.
                          1.0 : la règle ne marchait presque jamais (24 lignes
                          STRAY dans tous les logs) : elle testait le camp du
                          missile, qui vaut 0 sur les missiles. Désormais un
                          missile compte s'il a visé un vaisseau ami (toi ou un
                          allié) dans les 2 dernières secondes.
  anticipate_shots (défaut true, 1.1) : anticipation des tirs, version 2.
                          Le canon ennemi vise avec ta vitesse d'il y a environ
                          1,25 s. Un obus rate donc quand ta vitesse a changé,
                          en travers de sa ligne de tir, entre ce moment-là et
                          son vol. Dans les logs du 28/11, avec moins de 10 u
                          d'écart les alliés sont touchés 55 % du temps, avec
                          35 à 60 u 12 %, au-delà 4 % ; écart médian 29 u pour
                          les alliés, 47 u pour toi.
                          Le mod sait quand chaque canon ennemi va tirer et où
                          il vise. Dès 1,4 s avant un tir qui le vise, l'allié
                          pousse à fond en travers de la ligne de tir (80 % de
                          son cap, le reste pour ses autres buts), d'un seul
                          côté, jusqu'à ce que la rafale soit passée : les obus
                          partent en rafale, à la file (63 % des obus relevés,
                          2 à 9 obus à 105 u l'un de l'autre), et 72 % des
                          obus qui touchent arrivent moins de 0,4 s après un
                          autre du même canon. Le côté : celui où sa vitesse
                          change déjà, sinon celui de sa route, sinon celui de
                          son élan, sinon vers le haut ; jamais vers un mur, le
                          sol ou le plafond. Moteurs à au moins 1,0 de force
                          pendant ce temps (l'IA du jeu demande 0,85 en
                          médiane quand il est visé ; toi tu es à 1,0), sauf
                          moteurs à 300° ou bloqués. Si l'écart prévu reste
                          trop petit (tireur proche, vol court), un boost court,
                          refusé si les moteurs sont chauds. L'écart voulu
                          couvre le vaisseau et l'ouverture du cône de la
                          rafale : rayon + 1,5 % de la distance + 10 u.
                          1.2 : log du 28/11 22:12 (v1.1) : obus reçus par les
                          alliés -28 % par minute, part des obus proches qui
                          touchent 27 -> 23 %, mais toujours 53 % quand le
                          tireur est proche (vol < 0,4 s) : la pleine poussée
                          ne donne qu'environ 30 u d'écart, et le boost était
                          refusé 65 % du temps (moteurs au-dessus de 200°, leur
                          température normale). Or un boost au moment du tir
                          fait passer les touches de 54 à 33 % de près (29 ->
                          16 % à moyenne portée). Donc :
                          - le boost d'anticipation part jusqu'à 260° et
                            s'arrête à 320° (les autres boosts : 200 / 300°) ;
                            mesuré : un boost entre 200 et 300° fait monter les
                            moteurs de +11° par seconde en médiane et atteindre
                            400° en 1 s dans environ 3 % des cas (sans boost :
                            1,5 à 3,4 %) ;
                          - tireur proche (vol < 0,5 s) : 30 % de la poussée
                            éloigne aussi du tireur, le long de sa ligne de tir,
                            pour allonger le vol des tirs suivants ;
                          - dans un coin (les deux côtés bloqués par un mur, le
                            sol ou le plafond), le côté tenu est gardé (la 1.1
                            le rechoisissait à chaque image).
                          1.3 : log du 29/11 01:21 (v1.2, 48 combats) : à courte
                          portée l'erreur de visée des alliés restait à 14 u
                          (toi 28 u) : l'esquive des obus en vol (SWERVE) prenait
                          tout le cap dans 78 % des tirs proches, en choisissant
                          le plus petit virage sans tenir compte du côté de
                          l'anticipation (avec elle 44 % de touches et 14 u
                          d'erreur, sans elle 30 % et 20 u). Désormais, parmi
                          les caps qui évitent autant d'obus en vol, elle prend
                          celui du côté tenu par l'anticipation (à moins
                          d'environ 70° de lui), et ce côté est lui-même un cap
                          essayé. Elle ne prend un autre côté que s'il évite
                          plus d'obus.
                          Remplace l'anticipation de la 0.67 (qui commençait à
                          force nulle et ne poussait fort qu'au moment du tir)
                          et coupe le zigzag pendant ce temps. Les missiles
                          passent avant. Le log écrit une ligne « ANTI » à
                          chaque nouveau côté choisi (tireur, délai, vol, ligne
                          de tir, poussée, raison, écart prévu et voulu) et
                          « ANTI prévu/voulu » dans la ligne de l'allié.
  sprint (défaut true, 1.4) : l'allié prend de la vitesse pour un tir ou un
                          missile, comme toi. Tes logs (6 logs, position, ennemis,
                          obus) : tu prends ta vitesse pile pour l'arrivée de
                          l'obus (boost 33 % du temps quand il arrive dans 0,4 à
                          0,8 s, 10 % quand rien n'arrive avant 2 s ; 148 u/s
                          contre 102), et tu esquives tout droit, en travers de
                          la ligne de tir, en accélérant : 5 % de touches au-dessus
                          de 200 u/s (alliés à 120-200 u/s : 34 %). Tu es au-dessus
                          de 200 u/s 27 % du temps sous le feu proche, les alliés
                          2 %. Missiles : 6 % de dégâts pour toi, 14 % pour eux
                          (3 % quand un allié passe à plus de 160 u/s).
                          Pourquoi ils n'y arrivaient pas : l'IA du jeu vole avec
                          un régulateur de vitesse (poussée = masse x (vitesse
                          voulue x cap - vitesse) + poids). La vitesse voulue est
                          celle de croisière du vaisseau : une fois à cette vitesse
                          dans son cap, il ne fait plus que la tenir (+18 u/s en 1 s
                          contre +59 pour toi dans le même cas). Le boost et la
                          pleine poussée ne changeaient que la force, pas ce but.
                          Désormais (nouveau point d'accroche 0x140064b82, libre :
                          ni hf_ai ni hf_ally) :
                          - pendant l'anticipation d'un tir (de 1,4 s avant le tir
                            jusqu'à 0,3 s après l'arrivée de la rafale) et dans la
                            fenêtre d'esquive d'un missile verrouillé, la vitesse
                            voulue monte à 320 u/s (260 en 1.4 ; jamais plus bas
                            que celle du vaisseau) ; elle redescend en 1 s ensuite ;
                          - les moteurs sont tenus à 100 % pendant un sprint
                            (le régulateur relevé demanderait jusqu'à 200 %, ce
                            qui chauffe 4 fois plus), 160 % au plus avec un boost ;
                          - jamais droit sur le groupe ennemi (1.4.1 : cap à moins
                            de 41° environ pour ne pas démarrer, 32° pour couper un
                            sprint en cours ; 72° en 1.4), ni vers un bord, le sol
                            ou le plafond (place devant : 1,2 s à sa vitesse + 150 u,
                            au moins 400 u) : coupé en 0,3 s sinon ;
                          - pas de nouveau sprint à partir de 350° moteur, arrêt à
                            400° ou moteurs bloqués ; jamais pendant une retraite
                            (les règles de retraite ne changent pas) ;
                          - les boosts « visé par un » (FBOOST) et « foule »
                            (CBOOST) ne partent plus que si un tir est attendu ou
                            des obus arrivent : 78 % des boosts des alliés tombaient
                            hors du moment où l'obus arrive, et leurs moteurs étaient
                            à 300° ou plus 21 % du temps sous le feu, ce qui refusait
                            le boost au moment utile.
                          Ce que je ne copie pas : tu restes plus près des ennemis
                          (579 u contre 728 quand tu es visé) ; plus près, l'obus
                          vole moins longtemps.
                          1.4.1, d'après le log 1.4 (12:18) : presque tous les sprints
                          étaient coupés (0,8 s en médiane), surtout par des moteurs
                          à 400° ou plus après des coups (38 % du temps
                          d'anticipation) et par le cap vers les ennemis (37 %) ;
                          or l'anticipation vers eux n'avait que 17 % de touches,
                          contre 39 % sinon. Quand le sprint tournait (moteurs
                          froids) : 29 % de touches à bout portant contre 44 % sans,
                          6 % contre 15 % plus loin. Et la vitesse voulue des alliés
                          était déjà d'environ 220 u/s : 260 n'ajoutait presque rien.
                          Désactiver : "sprint": false.
  missile_wide_turns (défaut true, 1.5) : vol face aux missiles, d'après tes logs.
                          Plusieurs missiles : par missile, tu es touché 3 à 4 %
                          quel que soit leur nombre ; les alliés 5,7 % avec un,
                          9,2 % avec deux, 13 % avec quatre ou plus. Avec trois
                          missiles ou plus tu voles à 149 u/s (103 sans) en
                          virages de 417 u de rayon (17°/s) ; les alliés à 115 u/s
                          en virages de 285 u (21°/s).
                          - MWIDE (REMPLACÉ en 1.11.0 par MDASH) : deux missiles verrouillés ou plus attendus
                            dans les 4 s : grand virage engagé. Le cap devance le
                            mouvement de 30° d'un côté choisi une fois (place, loin
                            du groupe ennemi et des missiles) et gardé tant qu'il
                            reste dégagé (changement au plus une fois par seconde),
                            avec le sprint. L'épisode continue 1 s après le dernier
                            moment à deux missiles.
                          - Un seul missile, dans sa dernière 1,5 s, à 60 u/s ou
                            plus : 1,5 s avant l'arrivée, un allié qui traversait
                            déjà sa trajectoire et gardait son cap était touché
                            1,7 % du temps, 10,5 % quand l'esquive le faisait
                            tourner. MKEEP : il garde son mouvement s'il traverse
                            la trajectoire du missile (à 30° près au moins) sans
                            aller vers lui ; MBEND : sinon l'esquive ne tourne pas
                            de plus de 45° par rapport au mouvement.
                          - Sécurités : place devant (1,2 s à sa vitesse + 150 u,
                            au moins 400 u), sol, plafond, jamais droit sur le
                            groupe ennemi ; sinon l'esquive d'avant reprend.
  ally_flares (défaut true, 1.5) : dans le grand virage (MWIDE), tant que le
                          missile le plus proche est à moins de 2 s, l'allié lance
                          ses propres flares (la routine du jeu, comme hf_ai ;
                          hf_ai, ses points d'accroche et sa config ne changent
                          pas). Chaque lanceur garde sa cadence et ses munitions.
                          Avec des flares de hf_ai dans les 2 s avant l'arrivée,
                          5,6 % des missiles touchaient, 11,4 % sans. Garde le
                          correctif enable_flare_crash_fix de qol actif.
  flare_volley (défaut 8, 1.30.0) : flares par missile dans une salve (voir 1.30.0).
                          0 = jamais de flares, lanceurs bloqués tant qu'un
                          missile est verrouillé.
  flare_dodge_speed (défaut 100, 1.30.0) : vitesse en travers de la ligne du
                          missile (u/s) à partir de laquelle l'allié l'esquive
                          sans flares.
  aim_learning (défaut true, 1.31.0) : AIMFIX. L'allié corrige sa visée d'après
                          l'endroit où ses derniers obus sont passés (voir 1.31.0).
  aim_learning_max (défaut 0,8, 1.31.0) : part maximale de l'erreur moyenne
                          corrigée (0 à 1).
  ally_long_range (défaut true, 1.38.7) : LONGRANGE. Les canons des alliés au-dessus
                          de 57 mm tirent à n'importe quelle distance, au-delà de la
                          portée du jeu. 37 / 57 mm, ennemis et joueur : inchangés.
  dump_on_hit_range (défaut 1000, 1.31.0) : DUMP. Dès qu'un obus touche une cible à
                          moins de cette distance (u), les AK-100 / D-80 vident leur
                          chargeur à la cadence normale. 0 = jamais. Demande
                          aim_learning true (c'est lui qui voit les touches).
  shell_tap (défaut true, 1.32.0) : SHELLTAP. Petits coups de boost en travers d'un
                          obus sur le point de toucher (voir 1.32.0).
  reload_keep_away (défaut true, 1.5) : RELOAD. Après une pause de 6 s ou plus,
                          un ennemi tire une grosse rafale (16 obus en médiane,
                          6 après une courte pause) : il a rempli son chargeur.
                          Pendant la pause les alliés s'approchaient (902 -> 619 u
                          en médiane). Premier obus de la reprise : 33 % de touches
                          sous 500 u, 21 % à 500-800 u, 13 % au-delà. Désormais un
                          ennemi à chargeurs à moins de 850 u (jamais plus de 85 %
                          de la portée de l'allié) le repousse : (1 - d/850) x 1,5,
                          x 4 dès que ses chargeurs sont pleins à 70 %. Taille d'un
                          chargeur : le plus d'obus vus dans ce canon.
  hold_fire_friends (défaut true, 1.5) : HOLDFIRE. Un allié retient tous ses
                          canons tant que toi ou un autre allié êtes dans sa ligne
                          de tir (sa direction de visée, jusqu'à sa cible + 300 u,
                          couloir : rayon de l'ami + la moitié du sien + 40 u + 4 %
                          de la distance). Ligne de log HOLDFIRE (au plus une toutes
                          les 5 s par vaisseau).
  missile_armor_min (défaut 10, 1.9.0) : MSAVE. Un allié IA ne lance ses
                          missiles de vaisseau (Zenith) que sur une cible qui a au
                          moins ce nombre de plaques d'armure (MDL_ARMOR...) ;
                          sinon il les garde. Les rafales de hf_ai sont retenues
                          aussi. 0 = il tire comme le jeu de base. Ligne de log
                          MSAVE à chaque changement de cible ou de décision :
                          nombre de plaques de la cible, vitesse horizontale,
                          missiles « kept » (gardés, avec la raison : armour,
                          speed) ou « allowed » (autorisés).
  missile_max_speed_x (défaut 100, 1.9.0) : jamais de lancement de missile
                          tant que l'allié va plus vite que ça à l'horizontale
                          (u/s, dans un sens ou dans l'autre) ; 0 = pas de limite.
  missile_max_below       (défaut 45, 1.38.40) : jamais de lancement de missile sur une
                          cible à plus de tant de degrés en dessous de l'allié ;
                          0 = pas de limite.
  Étiquettes 1.5 dans la ligne de l'allié : MWIDE + / -, MKEEP, MBEND,
                          FLARES lancées/restantes, RELOAD pleins/proches, HOLDFIRE.
  1.5.1 / 1.6 (anticipate_shots et sprint, sans réglage nouveau) : d'après tes
                          vols (logs 1.4 à 1.5).
                          - De près (obus à moins de 0,7 s de vol, environ 470 u)
                            tu étais touché 15 à 26 %, les alliés 24 à 35 % ; plus
                            loin ils font comme toi. Dans les 1,25 s avant un tir
                            proche, tu poussais contre ton propre mouvement en
                            travers 45 % du temps : 6 % de touches (dans le même
                            sens 20 %, le long de la ligne 35 %, rien 42 %), et tu
                            boostais dans 70 % de ces moments (alliés 20 %).
                            ZIGZAG (« weave » dans la ligne ANTI) : pour un tir à
                            moins de 0,7 s de vol, la poussée latérale va contre la
                            vitesse en travers dès qu'elle dépasse 60 u/s d'un côté
                            ou de l'autre : elle ne se stabilise jamais.
                          - Coup de poussée : dans les 0,6 dernières secondes avant
                            un tir proche, le plafond de 100 % du sprint est levé
                            (jusqu'à ce que le jeu demande, au plus 160 %), moteurs
                            sous 400°.
                          - Sous les missiles (grand virage compris), même plafond
                            levé tant que les moteurs sont sous 300° : avec un
                            missile verrouillé, tes obus touchaient 9 % (179 u/s),
                            ceux des alliés 19 % (115 u/s).
                          - Surveillance du blocage (« stalled ») : 0,5 s dans la
                            fenêtre de visée du canon (1,25 s avant le tir) avec
                            moins de 15 u/s de changement de vitesse en travers, le
                            côté s'inverse (au plus une fois par seconde). Une vitesse
                            en travers presque constante dans cette fenêtre donnait
                            28 à 34 % de touches, 5 à 12 % sinon.
                          - Freinage (« brake ») : un nouveau côté qui prolongerait
                            un mouvement déjà à 110 u/s ou plus en travers freine à
                            la place.
  1.6.1 (log 1.6 du 30/11, 11:45) : la vitesse d'un allié suit une nouvelle
                          poussée en retard (+6 u/s en 0,5 s, +33 en 1 s ; toi +30 et
                          +63 en inversant sans boost).
                          - L'anticipation démarre 1,9 s avant le tir (1,4 avant).
                          - Le zigzag s'inverse dès 40 u/s en travers (60 avant).
                          - Tir proche (moins de 0,7 s de vol) : l'anticipation prend
                            tout le cap (80 % avant) ; 24 % des tirs proches arrivaient
                            avec un cap le long de la ligne de tir : 50 % de touches.
                          - Coup de poussée avant un tir proche : moteurs sous 330°
                            (400 avant) ; moteurs à 500° ou plus sous le feu : 14 % du
                            temps en 1.6 contre 9 % en 1.5.
  fast_thrust (défaut false depuis 1.7.2, voir plus bas) : FAST. Le jeu ne transmet pas aux moteurs
                          d'un vaisseau IA la poussée qu'il calcule : il la lisse
                          (moyenne de la nouvelle et des 5 dernières, à chaque
                          image). Après une inversion, la poussée réelle est encore
                          dans l'ancien sens à 0,1 s, nulle vers 0,2 s, à 50 % à
                          0,44 s. Tes moteurs à toi reçoivent ta direction telle
                          quelle (mêmes tuyères, même rotation). Modèle avec les
                          tuyères : un allié gagnait +0 à +7 u/s en 0,5 s (mesuré
                          +6 à +17), toi +30. Désormais, pendant une esquive
                          (anticipation, zigzag, freinage, blocage, écart ou
                          freinage face à un obus, esquive de dernière seconde d'un
                          missile), la mémoire du filtre est remplacée par la
                          nouvelle poussée : les moteurs la suivent tout de suite,
                          comme les tiens. Hors esquive, le lissage du jeu reste.
                          Jamais en retraite. Quelle que soit la température des
                          moteurs depuis la 1.7.1 (voir plus bas).
                          Point d'accroche 0x1400652d7 (vérifié au démarrage ;
                          s'il est déjà modifié, seule cette fonction est coupée).
                          Ligne FAST à la fin de chaque esquive : début, raison
                          (missile, swerve, shellbrake, ou celle de l'anticipation :
                          weave, brake, stalled, held...), durée, nombre d'images
                          où le filtre a été vidé. Étiquette FAST dans la ligne de
                          l'allié.
                          À savoir (lu dans le jeu, non modifié) : sur un vaisseau
                          IA, quand un moteur se bloque à 500°, le moteur placé en
                          miroir s'arrête aussi ; ton vaisseau n'a pas cette règle.
  1.7.1 (log 1.7 du 30/11, 22:44) : obus de 0,4 à 0,7 s de vol, touches sur
                          les alliés : 22 % quand la réponse immédiate couvrait toute
                          la fenêtre de visée (toi 19 %), 42 à 48 % sinon.
                          - Plus de limite de température pour la réponse immédiate
                            (la 1.7 la coupait à 400°). Au-delà de 400°, la chaleur
                            vient des coups reçus : 99 % de ces secondes suivent de
                            moins de 8 s un saut de 100° ou plus en une seconde,
                            aucune ne vient d'une montée sous la poussée. La limite
                            coupait donc la réponse juste après un coup, quand la
                            suite de la rafale arrivait (la moitié des obus proches).
                          - Zigzag : une fois que le canon a pris sa référence
                            (1,25 s avant le tir), le côté est tenu jusqu'à l'impact
                            de l'obus (+0,3 s), sans se retourner. Avant ce moment le
                            zigzag continue. Côté tenu : 13 % de touches (15 obus),
                            zigzag retourné dans la fenêtre : 24 % (54). La
                            surveillance du blocage (« stalled ») reste. Seulement
                            avec fast_thrust (sinon le zigzag de la 1.6.1 reste).
  1.7.2 (log 1.7.1 du 01/12, 15:14, 24 combats) : retour aux réglages de la 1.6.
                          Obus proches qui touchent hors retraite : alliés 30 % (1.7 :
                          25 %, 1.6 : 21 %), toi 16 %. Avec la réponse immédiate
                          active 99 % du temps sous les obus, le vaisseau atteint la
                          vitesse demandée et la garde : sa vitesse en travers change
                          moins entre la visée du canon et l'impact (moins de 20 u/s
                          sur 32 % des tirs, contre 21 % en 1.6 et 13 % pour toi). À
                          changement de vitesse égal, les touches n'ont pas bougé.
                          Le retard du lissage du jeu faisait varier leur vitesse.
                          - fast_thrust désactivé par défaut (le code reste ; la
                            tenue du côté sans zigzag se coupe avec lui).
                          - Anticipation 1,4 s avant le tir (1.6.1 : 1,9).
                          - Zigzag à 60 u/s (1.6.1 : 40).
                          - Tirs proches : part normale de l'anticipation (0,8 ; la
                            1.6.1 lui donnait tout le cap).
                          - Coup de poussée face à un tir proche jusqu'à 400° moteur
                            (1.6.1 : 330°).
                          Les valeurs de la 1.6.1 compensaient le retard des moteurs et
                          n'avaient jamais été mesurées seules.
  1.8.0 (logs 1.7.1 du 09/12, 16:45 à 19:34, 7 parties, 102 alliés) : plus
                          de zigzag, une seule poussée par tir, gardée jusqu'au bout.
                          Échecs 16 / 102 (16 %), obus proches qui touchent : alliés
                          29 %, toi 18 %. 80 % des obus volent moins de 0,2 s : rien
                          ne déplace le vaisseau après le tir, seule compte sa vitesse
                          en travers au moment du tir. Obus de moins de 0,2 s, selon
                          la vitesse du vaisseau au tir : moins de 50 u/s, alliés 40 %
                          touchés (toi 18 %) ; 150-200 u/s, alliés 22 % (toi 13 %).
                          Vitesse médiane au tir : toi 115 u/s, alliés 76. Le zigzag
                          retournait la poussée dès 60 u/s en travers et gardait les
                          alliés lents juste devant les canons.
                          - Zigzag de l'anticipation supprimé (1.7.2 : poussée
                            retournée à 60 u/s en travers pour les tirs de moins
                            de 0,7 s de vol).
                          - Surveillance du blocage (« stalled ») supprimée (elle
                            retournait aussi le côté).
                          - Le côté choisi est tenu de la visée du canon jusqu'à
                            l'impact et toute la rafale, avec ou sans fast_thrust.
                          - Anticipation à partir de la visée, 1,25 s avant le tir
                            (1.7.2 : 1,4 s).
                          - Choix du côté, comme toi : s'il glisse à 40 u/s ou plus
                            en travers de la ligne de tir, il pousse à l'inverse de
                            sa glissade (« reverse » dans la ligne ANTI) ; si ce
                            côté est bouché (sol, plafond, mur), il accélère dans
                            son sens avec le coup de boost (« accelerate »). Glissade
                            plus lente : changement déjà en cours, sinon sa route,
                            sinon vers le haut. Choisi une fois par tir, tenu
                            jusqu'à l'impact. Dans les logs 1.4 à 1.5, quand tu
                            poussais à l'inverse de ta glissade face à un tir proche,
                            tu étais touché 6 % du temps. (1.7.2 : le zigzag
                            retournait la poussée à chaque fois que la glissade
                            dépassait 60 u/s, et freinait au-delà de 110 u/s.)
                          - Balancement de la trajectoire supprimé (point 24 : en
                            traversée ou fuite sur le côté, haut/bas au hasard
                            toutes les 2 à 3,5 s, 40 % de la poussée ; visé en
                            ligne droite à plus de 80 u/s pendant 1,5 s, ondulation
                            en travers, 80 % et toutes les 1 à 2 s sous 2 viseurs ou
                            plus). Le tag WEAVE disparaît de la ligne de debug.
                          - « Rester en mouvement » quand il ne glisse pas encore :
                            le côté qui monte (avant : le côté au hasard du
                            balancement).
  1.9.0 (demande de Stereosourcil, sans log) : missiles gardés pour les cibles
                          blindées. Un allié IA ne lance ses missiles que sur une
                          cible qui a au moins 10 plaques d'armure
                          (missile_armor_min). Le mod n'accroche rien : le jeu ne
                          lance que si le compte à rebours de lancement du vaisseau
                          est à 0, et le mod le garde à 0,5 s tant que la cible n'est
                          pas assez blindée, ou tant que l'allié va à plus de
                          100 u/s à l'horizontale (missile_max_speed_x). Ligne
                          MSAVE dans le log. Avant : l'allié tirait sur n'importe
                          quelle cible, à n'importe quelle vitesse.
  1.9.1 (log du 09/12, 21:50, dernier combat) : une seule décision par tir.
                          L'allié 0x9d6dc070 a été détruit 7 s après son arrivée. À
                          t 654, l'anticipation choisit d'accélérer (repartir dans
                          l'autre sens l'envoyait dans le mur), mais le pas de côté
                          face aux obus poussait ailleurs avec une force de 6. Le
                          cap final ne gardait que 58 % de la poussée en travers :
                          vitesse en travers de 76 à 85 u/s en 1,2 s, au lieu des
                          70 u d'écart prévus. L'obus a touché un moteur (135 ->
                          739°), les moteurs se sont bloqués, et 2 missiles ont fini
                          un vaisseau immobile.
                          - Pendant que l'anticipation pousse, le pas de côté face
                            aux obus ne pousse plus jamais à l'opposé de son côté (il
                            garde sa part dans les autres directions). Avant : les
                            deux s'additionnaient.
                          (L'ancienne esquive PREFIRE de la 0.67 ne poussait déjà
                          plus depuis la 1.1 : elle n'est qu'affichée dans le log.)
  1.10.0 (demande de Stereosourcil : « évite les tirs croisés ») : 5 logs du 27/11 au
                          09/12, 9 000 obus passés à moins de 250 u. Face à un seul
                          canon, un allié raté traversait la ligne à 57 u/s
                          (médiane). Sous un tir croisé (deuxième ligne à 45° ou
                          plus, arrivée à moins de 1,5 s), il ne traversait plus
                          chaque ligne qu'à 40 u/s : sa poussée en travers d'une
                          ligne le faisait glisser dans l'axe de l'autre. Le joueur
                          reste à 95-105 u/s en travers des deux.
                          - Esquive : quand un deuxième canon arrive dans la même
                            fenêtre de 1,5 s avec une ligne à 45° ou plus, la poussée
                            prend le milieu des deux côtés « en travers » (celui de la
                            deuxième ligne qui va avec le côté choisi). Le côté choisi
                            (règle de Stereosourcil : contre la glissade, sinon accélérer)
                            ne change pas. La poussée partagée réduit l'écart attendu,
                            ce qui déclenche le boost de tir au besoin. Log : tag
                            « CROSS <angle> » après ANTI, et « crossfire: second line
                            at ... » dans la ligne ANTI. Avant : seul le tir le plus
                            urgent comptait.
                          - Position (XFIRE) : visé par deux canons dont les lignes
                            font entre 60° et ~110° (au-delà, c'est la règle « jamais
                            entre deux ennemis »), poussée de 3 (moitié à 60°, entière
                            à 90°) loin du milieu des deux tireurs, jamais vers le sol
                            quand il est bas. Les deux tireurs finissent du même côté
                            et une seule esquive traverse les deux lignes. Log : tag
                            « XFIRE <angle> », poussée XFIRE dans le top.
  1.11.0 (log du 09/12, 22:27, et la façon de faire de Stereosourcil) : l'allié
                          0x3b128ca0 arrive au bord droit, sous trois ennemis placés
                          plus haut. La garde du bord le fait descendre (« loin
                          d'eux en hauteur »), puis le beam et le virage à plat
                          contre les missiles l'envoient à gauche, sous eux. Le cap
                          penche de 0,37 vers le bas à y -500 : les deux sprints
                          sont coupés (sécurité du sol). Le grand virage MWIDE
                          change de côté 2 fois en 2 s. Sa vitesse passe de 175 à
                          57 u/s sous trois missiles qui tombent. Un missile le
                          touche (100 -> 81 %), puis un moteur à 763°, un incendie,
                          des obus : retiré du combat à 69 %. Stereosourcil : « je serais
                          resté à droite et parti vers le haut » et « j'aurais
                          foncé tout droit en larguant les flares ».
                          - Jamais sous les ennemis : un cap qui va vers leur x
                            sans monter, plus de 300 u sous leur centre, est
                            remplacé par « son côté et vers le haut » (0,8 vers
                            l'extérieur, 0,6 vers le haut ; il faut 400 u de place
                            et être sous la limite haute). Ça vaut pour la cassure
                            contre un missile (tag BREAK-UP ; un côté déjà verrouillé
                            sous eux n'est plus gardé), et pour le beam (BEAM-UP,
                            s'il croise encore la trajectoire du missile). Le retour
                            au centre (MCENTER) ne joue plus si le centre est sous
                            eux.
                          - Garde du bord et glissade le long d'un bord : avec les
                            ennemis au-dessus, la sortie se fait vers le haut (tag
                            WALL-UP). Avant : vers le bas, loin d'eux en hauteur.
                          - MDASH remplace MWIDE : sous 2 missiles ou plus, une
                            seule ligne droite à fond (sprint, boost, dépassement
                            de puissance jusqu'à 300°), avec les flares quand le
                            missile le plus proche est à moins de 2 s (inchangé). La
                            ligne est le cap actuel s'il est dégagé (pas vers le
                            groupe ennemi, pas sous lui, de la place devant, ni
                            sol ni limite haute), sinon « son côté et vers le
                            haut », sinon le meilleur cap tourné de 30, 60 ou 90°.
                            Elle est gardée tant qu'elle reste dégagée, et changée
                            au plus une fois par seconde. Avant : virage de 30° d'un
                            côté, qui changeait de côté.
                          - Sprint près du sol : un cap qui descend ne coupe plus
                            le sprint, la partie vers le bas est retirée du cap et
                            il sprinte à l'horizontale (tag LEVEL ; pareil près de
                            la limite haute pour un cap qui monte). Avant : sprint
                            coupé.
  1.12.0 (log du 10/12, 20:20, demande de Stereosourcil) : les extincteurs
                          partaient pour rien. Sur 9 charges, 8 sont parties pour
                          « moteurs au-delà de 500° » dès que le vaisseau était
                          marqué en feu (0,0 s de feu ; une fois avec un moteur à
                          441°). Ensuite l'allié n'en avait plus : 3 des 8 échecs
                          du log sont des retraits « en feu sans extincteur ».
                          Dans le jeu, la vraie perte de carburant est un
                          réservoir en feu : il gagne 200°/s, ne s'éteint jamais
                          seul et finit détruit avec son carburant (la capacité
                          tombe de 40000 à 120000 d'un coup, 3000 à 11000 de
                          carburant par seconde au lieu de 400 à 1200).
                          - Une charge part seulement quand un réservoir qui
                            contient encore du carburant brûle ET qu'un module
                            d'extincteur chargé est à 30 unités ou moins de lui
                            (au-delà, le jeu ne le refroidit pas : la charge
                            serait perdue).
                          - Supprimés : moteur au-delà de 500°, missile dans
                            moins de 5 s, feu qui dure 1,5 s.
                          - Inchangé : jamais la dernière charge, au plus une
                            charge toutes les 3 s, règle de retraite en feu sans
                            extincteur.
                          Ligne de log : « FSS ... (tank burning) : N left
                          before, tank T (température), fuel (carburant du
                          réservoir), module (distance) ».
  1.12.1 (logs du 10/12, 20:20 et 20:51) : deux erreurs près du sol.
                          - 20:51, t 14-17 : l'allié 0x3a4daca0 monte à 200 u/s à
                            y -477, au milieu de la carte ; les canons visent
                            au-dessus de lui. L'esquive voulait repartir vers le
                            bas (environ 50 u suffisaient), mais toute descente
                            était interdite sous y -550 : elle a accéléré vers le
                            haut (ANTI « accelerate ») et il a pris la volée
                            suivante (moteurs 235 -> 1073°). Stereosourcil : « descendre
                            un peu aurait suffi ».
                            Maintenant l'esquive (et le sprint qui la suit) peut
                            descendre tant qu'il reste 150 u (50 voulus + 100 de
                            marge) plus 1 s de sa vitesse de chute avant y -250.
                            Avant : jamais sous y -550. Les cassures contre les
                            missiles gardent l'ancienne limite.
                          - 20:20 : un allié à 71 %, sans menace, est descendu à
                            100-140 u/s depuis y -640 jusqu'au sol. Garde du sol :
                            s'il doit passer sous y -250 dans les 2 s à sa vitesse
                            de chute, la partie descendante du cap est retirée et
                            le cap remonte (à fond dès 120 u/s de chute, au moins
                            30 %). Toujours, repli compris. Tag GROUND.
                          Dans le log : ANTI ... (reverse) au lieu de
                          (accelerate) dans ce genre de cas ; GROUND près du sol.
  1.13.0 (demande de Stereosourcil, 10/12) : voir le cap voulu de chaque allié dans le
                          simulateur et proposer sa propre correction.
                          Nouvelle ligne COURSE (avec player_log, 4 par seconde
                          et par allié, comme STRACK) : la direction envoyée par
                          le mod, celle de l'IA du jeu (stock), la règle qui a
                          décidé (GROUND, LEAVING, MDASH, ANTI, sinon la plus
                          forte poussée : DODGE, ROOM, XFIRE... ; STOCK si
                          aucune), la raison de l'esquive (anti reverse,
                          accelerate...), les 3 plus fortes poussées, les tags
                          (GROUND LEVEL SPRINT MDASH BEAM LEAVING), missiles et
                          canons qui le visent. Journal seulement : le vol ne
                          change pas.
                          Simulateur, onglet 4 : flèche en pointillés = cap voulu
                          (avec le nom de la règle), clic sur un allié = détail ;
                          « Mode correction » : clic sur l'allié puis là où tu
                          l'aurais envoyé, commentaire, « Enregistrer » ->
                          Modloader\logs\corrections\<log>.json. Pour l'analyse :
                          py -3 tools\corrections.py (règle corrigée, écart
                          d'angle, ce qui s'est passé dans les 3 s).
  1.13.1 (première correction de Stereosourcil dans le simulateur, log du 10/12 20:51,
                          A1 à +25 s, « plus loin des ennemis ») : A1 glissait vers
                          le bas à 100 u/s, à 210 u au-dessus d'un ennemi qui
                          descendait comme lui. L'esquive d'un tir a pris le côté
                          bas (elle ne regardait pas les ennemis) : la distance est
                          restée à 205-215 u plus d'1 s ; la route de Stereosourcil
                          l'ouvrait à 344 u en 1,6 s. Il a perdu 3 puis 5 %.
                          Maintenant, avec un ennemi à moins de 450 u (la distance
                          de CLOSE), l'esquive prend d'abord le côté qui s'éloigne
                          de lui (si la poussée s'en écarte d'au moins 0,2 en
                          cosinus) ; un côté gardé qui va vers lui est abandonné et
                          choisi à nouveau. Murs, sol et plafond passent toujours
                          avant. Avant : glissade, côté gardé, route, haut.
                          Dans le log : ligne COURSE « anti away ».
  1.13.2 (log du 10/12 22:33, 1.13.1, 6 combats contre 3 : 9 échecs sur 12, touche
                          alliés 22 % / toi 23 % ; 4 corrections de Stereosourcil, dont 3
                          sur un côté d'esquive « gardé ») :
                          - Le côté choisi contre un tir n'est plus gardé que pour
                            les salves du même canon. Avant, n'importe quel autre
                            tir qui croisait ce côté le prolongeait (jusqu'à 4 s) :
                            1 798 lignes COURSE sur 1 809 disaient « held ». Un
                            tir d'un autre canon qui arrive plus tôt fait choisir
                            le côté à nouveau, en travers de sa ligne (« plus
                            perpendiculaire », « E3 recharge ») ; plus aucun tir
                            en route : le côté gardé s'arrête et les autres règles
                            reprennent le cap.
                          - La raison d'origine reste dans le log : « held away »,
                            « held reverse »... (avant : « held » seul, on ne
                            voyait pas ce que faisait la 1.13.1).
                          - Nouvelle règle ALIGN (Stereosourcil : « s'aligner avec le plus
                            d'ennemis », pour qu'ils tirent tous du même côté et
                            éviter les tirs croisés). Sans tir ni missile en route
                            et avec 2 ennemis ou plus, l'allié cherche, à moins de
                            1500 u, le point d'où les ennemis tiennent dans l'angle
                            le plus petit (1° compté pour 50 u de trajet), hors des
                            murs, entre y -1300 et y -400, jamais à moins de 450 u
                            d'un ennemi ni sous lui, et pousse vers lui (6 au plus)
                            s'il gagne au moins 8°. Sur la correction du combat 2
                            à +48 s : angle 82° -> 15°, direction à 11° de la
                            flèche de Stereosourcil. Dans le log : « rule ALIGN » ou
                            ALIGN dans « top ».
  1.13.3 (log du 11/12 19:14, 1.13.2, 1 combat contre 3 : 0 échec sur 2, touche
                          alliés 25 % / toi 27 % ; Stereosourcil : les alliés se regroupent
                          au même endroit, et « il faut vraiment qu'ils s'éloignent de
                          l'ennemi qui bientôt leur tire dessus ») :
                          - L'esquive s'éloigne du canon qui va tirer : pour un tir
                            proche (vol de moins de 0,7 s, tiré dans moins de 1,25 s),
                            le cap ajoute au côté choisi une part le long de la ligne
                            de tir, en s'éloignant du canon (0,6 de la poussée en
                            travers, soit environ 86 % en travers après mise à
                            l'échelle). Jamais vers le canon ni vers un mur, le sol ou
                            le plafond. Avant : rien le long de la ligne (correction
                            de +24,9 s : le mod partait vers le canon, à 118° de toi ;
                            maintenant environ 30°). Tir plus lointain : cette part va
                            vers le point ALIGN de l'allié s'il est de ce côté.
                          - Nouvelle poussée AWAY entre les tirs : chaque ennemi qui
                            vise l'allié à moins de 800 u le repousse (jusqu'à 6 au
                            contact). Avant, seul CLOSE agissait, à moins de 450 u et
                            sans regarder qui vise.
                          - ALIGN, un point par allié : aucun point à moins de 500 u
                            d'un autre vaisseau ami (toi compris) ni du point visé par
                            un autre allié. Dans ce log, les deux alliés étaient dans le
                            tiers gauche de +45 s à la fin.
                          - Dans le log : « along away » ou « along align » à la fin de
                            la ligne COURSE ; « rule AWAY » ou AWAY dans « top ».
  1.13.4 (demande de Stereosourcil, sans log) : l'option ally_player_reload (alliés IA
                          qui rechargent à la vitesse du joueur) et son multiplicateur
                          ally_reload_factor sont retirés, avec leur accroche dans le
                          jeu (Part_Tick, 0x1400554b3). Elle était désactivée dans la
                          config de Stereosourcil, et hf_ai règle déjà la vitesse de recharge
                          des IA. Si ces deux clés restent dans behavior.json, elles
                          sont ignorées.
  1.14.0 (demande de Stereosourcil, sans log) : recharge du jeu de base pour toutes
                          les IA. Avant : hf_ai.json met alliés et ennemis à 1,75 (la
                          vitesse du joueur) ; jeu de base : 1,0 pour tout vaisseau IA.
                          Un seul réglage, ai_reload_stock (true) : true annule la
                          modification de hf_ai, false la garde. Juste avant le décompte (celui
                          de hf_ai ou celui du jeu), le mod ajoute au délai de recharge
                          l'écart entre le taux qui va être appliqué et celui du jeu :
                          après le décompte, le canon a rechargé exactement au taux
                          du jeu. Le taux de hf_ai est lu dans hf_ai.json (sans le
                          modifier). Ton vaisseau n'est pas concerné. Dans le log, au
                          démarrage : « AI ships reload at the stock game rate », puis au
                          premier tir « RELOADSTOCK countdown hf_ai | allies 1.75 ->
                          1.00, enemies 1.75 -> 1.00 ».
  1.14.1 (log du 11/12 20:11, 1.14.0, 4 combats contre 3 : 5 échecs sur 8,
                          touche alliés 22 % / toi 10 % ; 5 corrections de Stereosourcil) :
                          - Glisser le long du mur : un côté d'esquive qui part dans
                            un mur, le sol ou le plafond garde son côté, sans la part
                            bloquée, s'il reste au moins 50 % en travers de la ligne de
                            tir. Avant : l'allié changeait de côté (« accelerate » ou
                            « room »). Correction de +36,7 s (« erreur grave et
                            évidente ») : en haut à droite contre le mur droit, il
                            accélérait vers le bas à gauche ; il monte maintenant tout
                            droit, comme ta flèche. Log : « held wall ».
                          - Missile en route (moins de 4 s) : l'esquive des obus choisit
                            le côté qui s'éloigne du missile, avant même celui qui
                            s'éloigne de l'ennemi proche ; un côté gardé vers le missile
                            est abandonné. Corrections de +71 et +73 s : un missile lent
                            venait d'en haut à gauche, l'allié montait vers lui puis
                            partait contre le mur gauche ; touché à +74,7 s. Log :
                            « held missile ».
                          - Garde missile : un missile à moins de 2 s, le cap final
                            n'est jamais à moins de 60° de la direction du missile ; il
                            est tourné au bord de ce cône, du côté où il penchait déjà.
                            À +73,9 s le cap montait droit sur le missile (0,9 s avant
                            l'impact). La garde du sol passe toujours après. Log : tag
                            MGUARD.
  1.14.2 (log du 11/12 20:40, 1.14.1, 5 combats contre 3 : 1 échec sur 10,
                          touche alliés 18 % / toi 14 % ; 3 corrections de Stereosourcil) :
                          - Canon proche : un ennemi à moins de 450 u qui vise l'allié
                            et tire dans moins de 1,25 s coupe les règles qui font
                            monter (glissade du mur vers le haut WALL-UP, « jamais
                            sous les ennemis ») ; le cap final n'est jamais à moins de
                            60° de ce canon (tourné au bord du cône, comme MGUARD).
                            Correction de +71,5 s (« il fallait descendre ... il était
                            trop près ») : l'esquive allait en bas à gauche, mais le mur
                            et la règle du dessous le faisaient monter droit sur un
                            canon à 290 u. Log : tag GGUARD.
                          - Sprint : un sprint pour un tir n'est plus coupé parce que
                            le cap va vers le groupe ennemi, sauf si un ennemi est à
                            moins de 450 u devant (à moins de 60° du cap). Avant : 51
                            sprints coupés sur 91, dont 13 seulement par la chaleur ;
                            vitesse des alliés (10 % du temps au-dessus) 162 u/s, toi
                            217. Correction de +99,5 s (« plus de vitesse l'aurait
                            sauvé »). La ligne SPRINT dit maintenant pourquoi il est
                            coupé : « cut (foes) », room (place), ground (sol), high
                            (trop haut), hot (chaud), locked (moteur bloqué), leaving
                            (retraite), no dodge, no course. Avant : « cut (blocked or
                            hot) ».
                          - Correction de +105,9 s : l'allié était déjà en retraite
                            (hf_ally), non touché.
                          - Glissade le long d'un mur vers le haut (WALL-UP, 1.11.0)
                            seulement quand un missile verrouillé vise l'allié.
                            Stereosourcil : « jamais sous les ennemis » venait d'un cas de
                            missiles. Sans missile, la glissade s'éloigne des
                            ennemis en hauteur (vers le bas s'ils sont au-dessus),
                            comme avant 1.11.0.
                          - UNDER, sous l'ennemi pour tirer (Stereosourcil : « se mettre
                            sous un ennemi, quand la menace est absente, est une
                            opportunité excellente si l'allié tire bientôt », « une
                            manœuvre courte et agressive », « au ras du sol ») :
                            aucun obus ennemi prévu dans les 1,25 s, aucun missile
                            sur l'allié, un de ses canons tire dans moins de 2 s, un
                            ennemi à moins de 800 u : l'allié va 300 u sous lui
                            (jamais plus bas que y -150, au moins 150 u sous lui),
                            poussée 6, qui faiblit à 150 u du point. Pendant ce
                            temps, ALIGN, AWAY (s'éloigner du canon qui vise), CLOSE
                            (trop près) et la place pour casser (ROOM) ne jouent
                            pas. La garde du sol reste. Tag UNDER.
                          - BELOW supprimé (Stereosourcil : « ça sert à rien de longtemps
                            en dessous ») : la poussée permanente pour rester sous
                            les ennemis (below_target_weight 3, offset 400, jamais
                            plus bas que y -450). Les clés de behavior.json sont
                            ignorées. La ligne de debug n'a plus « below ... (y,
                            under y) », seulement « y ».
  1.14.3 (log du 11/12 20:40, 1.14.1 ; les esquives de missiles de Stereosourcil,
                          « irréprochables, même sous pression ») :
                          - MBEAM, l'esquive des missiles de Stereosourcil. Dans ce log :
                            51 missiles sur toi, 1 seul touché, 43 de tes 66
                            approches sous 2 missiles ou plus. Angle de ta course à
                            la ligne du missile (90° = de travers, 0 = fuite) :
                            86° à 3 s, 95° à 2 s, 102° à 1 s, 101° à 0,5 s ; les
                            alliés 39°, 59°, 58°, 47° (ils fuient en biais). Ta
                            vitesse environ 120 u/s, environ 85 en travers ; tu
                            fais demi-tour pour un nouveau missile dans 18 cas sur
                            66 (alliés 2 sur 28) ; ni haut ni bas par principe.
                            Maintenant : dès 3 s avant le missile verrouillé le plus
                            proche, le cap est de travers à la ligne missile ->
                            allié, du côté où il glisse déjà (l'autre si ce côté va
                            dans un mur, le sol, la limite haute ou le groupe
                            ennemi ; les deux bloqués : la partie bloquée retirée).
                            Dans la dernière seconde, penché de 10° vers le
                            missile. Un autre missile devient le plus proche : de
                            travers à celui-là. Poussée pleine. Pendant ce temps
                            MDASH, le beam et les cassures ne pilotent plus ; les
                            flares, MGUARD, GGUARD et la garde du sol restent. Tag
                            MBEAM. Réglage missile_beam (true ; false = avant).
                          - UNDER (1.14.2) corrigé par Stereosourcil (« si l'allié est
                            au-dessus, inutile de faire la manœuvre, risque de
                            manquer de temps » ; « position de combat rapprochée
                            pour lâcher une salve dévastatrice ») : seulement un
                            ennemi plus haut que l'allié ; le point doit être
                            atteint en 2 s au plus (à sa vitesse, au moins 150
                            u/s) ; au moins la moitié de ses canons prêts dans les
                            2 s (avant : un seul canon).
  1.14.4 (log du 11/12 21:28, 1.14.3, 4 combats contre 3 : 3 échecs sur 8,
                          dont 2 par missile ; MBEAM tenait bien de travers : angle
                          des alliés 71°, 70°, 82° à 2 s, 1 s, 0,5 s, contre 59°,
                          58°, 47° avant) :
                          - Un allié détruit à 100 % de ses pièces : 0,6 s avant le
                            missile, MBEAM l'a retourné de 180° (140 -> 58 u/s). Un
                            autre touché (98 -> 79 %, puis incendie) après un
                            retournement 2,5 s avant, à 74 u/s, moteurs à 710°. Tes
                            demi-tours finissent tous 2 s ou plus avant l'impact.
                          - Maintenant : dans les 2 dernières secondes avant le
                            missile, le côté de MBEAM ne change plus, pour aucune
                            raison ; un mur, le sol ou la limite haute retirent
                            seulement la partie bloquée. Avant 2 s, il peut encore
                            changer de côté s'il va dans un bord ou le groupe
                            ennemi.
                          - Nouvelle ligne MBEAM (avec debug_log) à chaque choix ou
                            changement de côté : côté, raison (new missile, edge =
                            bord, enemy group), temps et distance du missile,
                            glissade, « locked » dans les 2 dernières secondes.
  1.14.5 (log du 11/12 21:41, 1.14.4, un combat : tes 2 corrections, toutes deux
                          sur ANTI ; obus touchés alliés 45 %, toi 11 % ; aucun
                          missile reçu) :
                          - +67,8 s (A1, l'échec : touché, feu, retrait) : ANTI
                            voulait descendre 1,2 s avant le tir, mais le frein
                            TURNF (0.97 : sous le feu, au-dessus de 80 u/s, jamais
                            plus de 60° hors du mouvement) l'a changé en montée
                            pendant 1,3 s. Maintenant, un tir dû dans moins de
                            1,25 s libère le côté d'ANTI de ce frein. Le log
                            affiche « TURNFREE ». Le frein reste sinon : mesuré sur
                            4 logs, ses secondes sont les plus sûres (0,8 % touché
                            dans les 2 s, contre 2,2 % ailleurs et 10 % sous
                            80 u/s).
                          - +29,7 s (A2, « partir vers le haut à droite, zone
                            dégagée ») : ANTI a pris l'autre côté, à ~100 u de la
                            limite basse, contre 1300 u libres de ton côté. Les
                            ennemis n'expliquaient pas ce choix (aucun à moins de
                            450 u). Maintenant, si un côté a moins de 300 u de
                            place et l'autre au moins trois fois plus, ANTI prend
                            le côté dégagé, même s'il faut traverser la salve (avec
                            le boost de tir si c'est dans le sens de la glissade).
                            Le log ANTI affiche « (clear) ». Avant : toujours
                            contre la glissade, sauf côté bloqué.
  1.15.0 (log du 11/12 23:49, 1.14.5, 8 combats : 2 échecs sur 16, le meilleur
                          à ce jour ; UNDER 22 s, aucun touché ; tes idées du
                          12/12) :
                          - OVER, UNDER en miroir : rien ne vient sur l'allié et
                            la moitié de ses canons tirent dans les 2 s ; il va
                            300 u au-dessus de l'ennemi le plus proche plus bas
                            que lui, si ce point est atteignable en 2 s, jamais
                            au-delà de la limite haute (-1550). Seulement si le
                            dessus de cet ennemi est peu blindé : dans chaque
                            colonne du navire (10 u), la pièce la plus haute est
                            celle qu'un tir d'en haut touche d'abord ; part des
                            colonnes où c'est une plaque < 25 %. Étiquette OVER.
                            Ligne TOPARMOR par ennemi : plaques, colonnes, part du
                            dessus blindé (et du dessous, pour vérifier le sens).
                          - Ennemi en 180 mm : ni UNDER ni OVER sur lui ni à moins
                            de 800 u de lui, et la poussée qui écarte l'allié de
                            l'ennemi agit jusqu'à 800 u (450 sinon). Étiquette
                            HEAVY. Ligne CALIBRE par ennemi : les clés de calibre
                            de ses canons et le nom du premier. Clé 25 supposée =
                            180 mm (hf_ally : 15 = 100 mm) : à vérifier dans le
                            premier log.
                          - Outil rapport.py : un log qui passe minuit comptait
                            mal les pertes (1 / 18 annoncé, 2 / 16 en vrai).
  1.16.0 (log du 12/12 00:22, 1.15.0, 4 combats : 3 échecs sur 8, tous le feu ;
                          touchés alliés 44 % / toi 39 % ; clé 25 = 180 mm
                          confirmée ; tes idées du 12/12) :
                          - BIGGUN : les canons de 180 mm d'un allié ne tirent
                            que si sa cible a au moins 70 % des pièces du plus
                            gros ennemi encore en vie (s'il ne reste que des
                            petits, le plus gros d'entre eux compte). Sinon ils
                            retiennent leur feu (minuterie de cadence tenue à
                            0,3 s, comme la retenue quand un ami est dans la
                            ligne) ; la cible du navire et ses autres canons ne
                            changent pas (le ciblage reste celui du jeu et de
                            hf_ally). Ligne BIGGUN à chaque changement : canons,
                            cible, ses pièces / celles du plus gros, hold / fire.
                          - SPRINTHOLD : un allié ne lance ses intercepteurs
                            (Sprint) que sur un missile qui le poursuit lui. Le
                            jeu vise le premier missile de sa liste de menaces ;
                            tant que celui-ci poursuit quelqu'un d'autre (toi ou
                            un autre allié), son délai d'intercepteur est tenu à
                            0,1 s. Les avions restent au jeu. Lignes SPRINTHOLD
                            (retenu / released) et SPRINT ... launched at
                            missile (chasing 0x..) à chaque lancement. Limite :
                            si le premier missile de la liste n'est pas le sien,
                            l'allié attend qu'il le devienne.
  1.16.1 (log du 12/12 00:39, 1.16.0 : BIGGUN et SPRINTHOLD vérifiés ; ta
                          demande) : les canons D-80 « Molot » (130 mm,
                          MDL_CANNON_130, le module au-dessus de l'AK-100)
                          suivent la règle de l'AK-100 (tirs espacés selon la
                          distance, rafales plus courtes de loin, mêmes
                          distances ak100_near / ak100_far / ak100_max_factor)
                          mais sans chargeur gardé en réserve. Réglage
                          molot_fire_control. Ligne au premier canon trouvé :
                          « D-80 fire control: first 130 mm gun found ».
  1.16.2 (log du 12/12 01:08, 1.16.1, ta correction combat 4 +12,3 s : « on
                          prend pas de risque, flare + prise de vitesse » ; A2
                          avait 3 missiles et 2 canons sur lui, ses premiers
                          leurres ne sont partis qu'à 1,4 s de l'impact sur 100
                          disponibles) : un allié lâche ses leurres dès 3 s avant
                          le premier missile s'il a 2 missiles ou plus sur lui,
                          ou 1 missile et au moins 2 canons qui le visent (avant :
                          seulement dans le virage large, 2 missiles ou plus, à
                          2 s). Les leurres partent au rythme du lanceur. Le
                          sprint reste coupé à 400° (pas changé, ton choix).
                          Dans la ligne de l'allié : « FLARES tirés/restants ».
  1.16.3 (log du 12/12 01:08, combat 4 : A2 est tombé de 164 à 87 u/s en
                          changeant 5 fois de cap en 1,3 s juste quand arrivaient
                          22 obus et 3 missiles ; ses moteurs touchés ont chauffé
                          à 1168°, puis il est resté entre 30 et 80 u/s pendant
                          9 s sous 3 canons et a été détruit) : un allié sprinte
                          dès qu'un missile verrouillé est à 4 s ou moins, ou que
                          2 canons ou plus le visent, s'il est sous 150 u/s (sans
                          attendre un tir annoncé). Pendant ce sprint, son cap ne
                          tourne pas de plus de 60° par demi-seconde ; l'esquive
                          de missile (MBEAM), la dernière seconde avant impact et
                          les gardes (missile, canon proche, sol) restent libres.
                          Garde-fous inchangés : moteurs à 350°, mur, sol,
                          ennemis devant. Dans le log : « SPRINT ... threat » et
                          le tag THREATTURN quand le virage est limité.
  1.16.4 (log du 12/12 01:33, 1.16.3 : 4 / 10 échecs, touchés alliés 20 % /
                          toi 22 %, vitesse moyenne alliés 114 u/s / toi 116 ;
                          ta correction combat 6 +65,8 s : « le flare l'a tué, le
                          missile était déjà trop près » : A2 a lâché ses leurres
                          de 2,9 s à 1,0 s avant le missile, 18 leurres à côté de
                          lui, touché 90 -> 68 %) : les leurres partent dès 5 s
                          avant le premier missile (avant : 3 s), mêmes
                          conditions (2 missiles, ou 1 missile et 2 canons), et
                          plus aucun leurre sous 1,5 s (avant : jusqu'au bout),
                          aussi dans le virage large.
  1.16.5 (log du 12/12 10:14, 1.16.4 : 4 / 12 échecs, tous dégâts ; touchés
                          alliés 21 % / toi 14 % ; leurres bien entre 5 et 1,5 s ;
                          4 de tes 8 corrections sur MBEAM, dont 2 alliés perdus :
                          combat 6 +108,3 s parti vers le bas dans la trajectoire
                          du missile, 97 -> 68 %, « il fallait remonter » ; +8,8 s
                          parti à gauche au lieu de droite loin des ennemis,
                          100 -> 77 % ; MBEAM partait 18 fois vers le bas pour 8
                          vers le haut) : le côté de l'esquive en travers du
                          missile se choisit maintenant ainsi : côté bloqué exclu
                          (bord, sol, plafond, groupe ennemi) ; puis le côté qui
                          éloigne de l'ennemi le plus proche (à moins de 1500 u)
                          si les deux côtés diffèrent nettement ; sinon le côté
                          du haut ; sinon le sens de la glissade (avant : toujours
                          la glissade). Dans les 2 dernières secondes, un nouveau
                          missile garde la glissade si l'allié glisse à 150 u/s ou
                          plus. Ligne MBEAM : « (away from enemy|up|slide) ».
  1.17.0 (log du 12/12 10:14, tes corrections combat 1 +95,0 s et combat 6
                          +63,2 s : « l'ennemi vient de tirer et il est exposé.
                          C'est le moment de frapper ! » ; les deux fois tu
                          fonçais droit sur l'ennemi le plus proche, à 640-700 u,
                          juste après son tir) : STRIKE. Si l'ennemi le plus
                          proche (à moins de 900 u) ne peut pas retirer avant
                          2 s, qu'aucun autre tir n'arrive sur l'allié dans les
                          1,5 s et qu'aucun missile n'est verrouillé sur lui,
                          l'allié fonce droit sur cet ennemi en sprint. Il arrête
                          dès que l'ennemi peut retirer dans moins de 1,25 s, qu'un
                          tir ou un missile arrive, ou à 200 u de lui. Les gardes
                          (sol, bords, canon proche) restent actives. Dans le
                          log : ligne « STRIKE 0x.. -> 0x.. | reloads in .. s |
                          at .. u », tag STRIKE dans COURSE, « SPRINT ... strike ».
  1.17.1 (log du 12/12 01:33, combat 6 +65,8 s : les leurres lâchés à côté
                          d'A2 ont attiré le missile sur lui ; ses leurres sont
                          passés de 30 à 12 alors que ce mod n'en avait lâché que
                          3 : le reste vient des leurres de hf_ai, qui partent
                          quand le missile est à 400 u, environ 1,7 s) : dans les
                          1,5 dernières secondes avant un missile verrouillé,
                          aucun lanceur de leurres de l'allié ne tire, ni pour ce
                          mod ni pour hf_ai (la minuterie de cadence du lanceur
                          est tenue). hf_ai, son point d'accroche et ton
                          hf_ai.json ne sont pas touchés ; les ennemis gardent
                          leurs leurres. Dans le log : tag FLAREHOLD, et une fois
                          « first late flares held on an ally ».
  1.17.2 (log du 12/12 11:11, 1.17.0, 1 combat : 1 / 2 échecs, A2 détruit en
                          15 s sous 5 missiles et 3 canons ; aucun STRIKE ; tes
                          3 corrections) :
                          - MBEAM, un côté par salve : A2 a pris un nouveau côté
                            pour chaque missile dans sa dernière 1,5 s (en bas à
                            droite, en haut, en haut à gauche, en bas à droite),
                            sa vitesse en travers est tombée de 211 u/s à presque
                            rien ; son premier côté était à 9° de ton cap. Un
                            nouveau missile arrivé moins de 0,5 s après le
                            dernier garde la même direction (« salvo ») ; dans
                            les 2 dernières secondes, un nouveau choix garde la
                            glissade (comme en 1.14.4, l'exception de la 1.16.5
                            est retirée).
                          - STRIKE part quand la moitié des canons de l'ennemi
                            le plus proche ou plus sont à 2 s ou plus de leur
                            prochain tir (avant : tous), et s'arrête quand plus
                            de la moitié peut tirer dans 1,25 s. Ligne STRIKE :
                            « .. % of its guns reloading ».
                          - ISOLATED (ta correction +99,5 s : « il aurait dû
                            s'approcher de l'ennemi le plus isolé ») : rien ne
                            vise l'allié, aucun tir prévu, aucun missile, pas
                            d'attaque en cours : il va vers l'ennemi le plus
                            éloigné des autres (au moins 800 u d'eux) jusqu'à
                            900 u de lui. Ligne « ISOLATED 0x.. -> 0x.. », tag
                            ISOLATED.
  1.18.0 (pour les tests automatiques, ta demande du 12/12) :
                          - nouveau réglage "autopilot_player" (false par
                            défaut) : à true, l'IA du jeu pilote ton vaisseau
                            comme un allié (hf_ai et les règles alliées de ce
                            mod s'y appliquent), pour des combats sans joueur.
                            Le jeu ne le fait pas de lui-même : ton vaisseau
                            n'est jamais inscrit dans sa liste de vaisseaux IA.
                            Le mod le fait piloter à la fin de chaque tour IA
                            (le drapeau IA n'est levé que pendant ce pilotage ;
                            le reste du jeu, hf_ally et le log PLAYER / STRACK
                            voient toujours ton vaisseau). Tes commandes moteur
                            passent avant celles de l'IA, qui gagnent. À
                            vérifier : la visée des canons, la fin du combat.
                            Ligne « AUTOPILOT the game's AI flies the player's
                            ship ... (kind, state, editor, arcade) ».
  1.18.1 (ton essai de 11:49 : le vaisseau piloté par l'IA tirait très rarement,
                          les alliés bien plus) :
                          - l'IA ne tire qu'avec un canon pointé à 1,4° de sa
                            visée ; ta visée de joueur (la souris) semblait
                            tirer tes canons ailleurs. Après chaque tour IA, ta
                            visée de joueur prend maintenant la valeur de celle
                            de l'IA.
                          - ligne de contrôle, une par seconde : « AUTOAIM ...
                            | ai aim .. deg | player aim before .. deg | guns
                            on aim n/m (error deg / loaded) ... » (un * = canon
                            dans la visée de l'IA).
  1.18.2 (ton essai de 12:02 : « ça déconne ») : les lignes AUTOAIM montraient
                          tes canons à 179-180° de la visée de l'IA dès qu'elle
                          restait stable : tes canons suivent bien la visée
                          écrite, mais elle était à l'envers (demi-tour). La
                          visée écrite est maintenant tournée de 180°. La souris
                          n'y était pour rien (sa valeur est écrasée à chaque
                          tour).
  1.19.0 (ta demande : accélérer le jeu sans toucher à la physique) :
                          - nouveau réglage d'essai "test_unlimited_speed"
                            (false par défaut). Le jeu avance d'un pas fixe de
                            1/50 s à chaque image puis attend pour tenir 50
                            images par seconde ; à true, il n'attend plus
                            (CORE_USE_SLEEP mis à 0) : les images s'enchaînent
                            aussi vite que le PC le permet, chacune toujours un
                            pas de 1/50 s, donc même physique, juste plus vite.
                            La vitesse varie selon la charge. Les délais
                            d'écran de hf_ally comptent en temps réel. Ligne
                            de log « SPEED frame limiter off ».
                          - tools\autotest.ps1 : enchaîne N combats du
                            Shipworks (Stereo, 2 alliés, difficulté 10, levier,
                            épées, Continuer), avec autopilot_player à true.
  1.20.0 (ta demande : accélérer encore pour les tests automatiques ; log
          12:46 avec test_unlimited_speed et frame_pacing de hf_perf à false :
          35 s de jeu en 18 s réelles, x1,9) :
                          - nouveau réglage d'essai "test_draw_every" (1 par
                            défaut = comme avant). À 4, le jeu ne dessine
                            qu'une image sur 4 (drapeau du jeu qui saute le
                            dessin d'une image) ; les autres ne font que la
                            simulation, toujours un pas de 1/50 s : même
                            physique. L'écran est saccadé. À utiliser avec
                            test_unlimited_speed à true et frame_pacing de
                            hf_perf à false. Ligne de log « DRAW one frame
                            in 4 ».
  1.20.1 (boucle d'essais automatique, log 12:51 : 13 combats en difficulté
          10, échecs 17 / 26, obus qui touchent 22 %) :
                          - les obus touchent 27-29 % sous 100 u/s, 21-22 %
                            à 100-150, 15-17 % à 150-200, 10 % au-delà (tous
                            vaisseaux pilotés par l'IA). Les seuils de « keep
                            moving » montent de 50 u/s : 150 (était 100), sous
                            le feu 170 (était 120), 3 tireurs ou plus 190
                            (était 140).
  1.20.2 (boucle, log 13:22 de la 1.20.1 : 10 combats, échecs 10 / 20 dont
          1 détruit (7 avant), obus qui touchent 20,5 % contre 22,0 %, mais
          les alliés restent surtout entre 50 et 100 u/s) :
                          - poussée de « keep moving » 5 (était 3).
  1.20.3 (boucle, log 13:35 de la 1.20.2 : 9 combats, obus qui touchent
          21,9 %, moins bien que la 1.20.1 (20,5 %)) :
                          - poussée de « keep moving » remise à 3.
                          - seuils de « keep moving » encore +50 u/s : 200
                            (était 150), sous le feu 220 (était 170), 3 tireurs
                            ou plus 240 (était 190).
  1.20.4 (boucle, log 13:48 de la 1.20.3 : 15 combats, obus qui touchent
          19,0 % (meilleur jusqu'ici : 22,0 puis 20,5), échecs 18 / 30) :
                          - seuils de « keep moving » encore +50 u/s : 250,
                            sous le feu 270, 3 tireurs ou plus 290.
  1.20.5 (boucle, log 14:30 de la 1.20.4 : 15 combats, obus qui touchent
          22,5 %, échecs 22 / 30 : moins bien) :
                          - retour aux seuils de la 1.20.3 (200 / 220 / 240),
                            relancés pour confirmer son 19,0 %.
  1.20.6 (boucle, log 14:46 de la 1.20.5 : 15 combats, obus qui touchent
          17,5 % : le gain de la 1.20.3 est confirmé (22,0 % au départ), mais
          les échecs restent hauts, 20 / 30) :
                          - sprint « menace » (missile verrouillé à moins de
                            4 s ou 2 canons qui visent) déclenché sous 200 u/s
                            (était 150).
  1.20.7 (boucle, log 15:01 de la 1.20.6 : 15 combats, obus qui touchent
          19,5 %, échecs 18 / 30 : moins bien que 17,5 %) :
                          - sprint « menace » de retour sous 150 u/s ;
                          - poussée de « keep moving » 2 (était 3 ; 5 était
                            moins bien en 1.20.2).
  1.20.8 (boucle, log 15:17 de la 1.20.7 : 15 combats, obus qui touchent
          19,5 %, échecs 19 / 30 dont 10 détruits : moins bien) :
                          - poussée de « keep moving » de retour à 3 ;
                          - sprint « menace » à partir de 3 canons qui visent
                            (était 2 ; monter sa vitesse en 1.20.6 était moins
                            bien).
  1.20.9 (boucle, log 15:32 de la 1.20.8 : 15 combats, obus qui touchent
          23,2 % (moins bien), échecs 16 / 30 (le moins de la série)) :
                          - sprint « menace » de retour à 2 canons : même
                            code que la 1.20.5, la meilleure.
  1.21.0 (Stereosourcil, 12/12) : bonus et malus des alliés.
          Constat (logs 14:46 et 15:01, autopilote) : à nombre d'obus égal,
          les alliés perdaient 3 à 4 fois plus de pièces par obus que toi
          (0,15-0,20 % contre 0,04-0,05 %). Cause trouvée dans le jeu : la
          fonction de dégâts (Body_ApplyDamage) multiplie par 0,6 les dégâts
          reçus par ton vaisseau (selon le mode de difficulté).
                          - nouveau réglage "ally_damage_taken" (0.6) : les
                            alliés pilotés par l'IA reçoivent 0,6 fois les
                            dégâts, appliqué après le test du blindage, comme
                            le jeu le fait pour toi. 1 = désactivé ;
                          - nouveau réglage "ally_damage_dealt" (0.6) : en
                            contrepartie, leurs canons rechargent 0,6 fois
                            moins vite (le jeu ne dit pas qui a tiré l'obus
                            au moment des dégâts, donc le malus porte sur la
                            cadence). Missiles et avions pas touchés. 1 =
                            désactivé ;
                          - ligne de log au lancement : « ALLYDMG allies take
                            x 0.60 damage ... », puis « ALLYDMG first hit on
                            ally ... » au premier coup reçu.
  1.21.1 (Stereosourcil, 12/12 : « annule le bonus et le malus ») :
                          - "ally_damage_taken" et "ally_damage_dealt" à 1 par
                            défaut (désactivés). Le code reste : mettre 0.6
                            pour les remettre. Essai de la 1.21.0 (log 16:21,
                            15 combats) : pièces perdues par obus 0,07 % chez
                            les alliés (0,15-0,20 avant), 1 détruit, mais 12
                            retraits pour feu sur 17 échecs ; combats 10 %
                            plus longs.
  1.21.2 (log 17:42, ta partie, 7 combats : alliés à 61-90 u/s de moyenne,
          sous 50 u/s 14 à 54 % du temps, toi 92-135 ; obus qui touchent
          alliés 36 %, toi 18 %) : log seulement.
                          - la ligne COURSE (avec player_log) se termine par
                            « speed .. thr .. .. temp .. lock . calm . boost .
                            sprint . role . » : vitesse, poussée demandée par
                            l'IA du jeu, moteur le plus chaud, moteurs bloqués,
                            poussée bridée pour refroidir, boost, sprint, rôle
                            donné par hf_ally. But : savoir ce qui freine les
                            alliés en vraie partie.
  1.21.3 (ta correction, log 18:15 combat 2 +8,4 s : A2 à 43 u à gauche d'un
          missile lâché qui filait droit, glissait à droite à 71 u/s, a fait
          demi-tour à gauche, 6 u/s, touché 2 s après) :
                          - l'esquive de base des missiles choisit le côté où
                            l'allié sera à l'impact (sa glissade comprise, 3 s
                            au plus), et non plus celui où il est. Avant : la
                            position seule.
  1.21.4 (log 19:00, 1 échec sur 8, obus alliés 17 % / toi 17 % ; tes 4
          corrections) :
                          - plafond des esquives (ANTI, MBEAM, MDASH) : le haut
                            n'est bloqué que si l'allié serait au-dessus de
                            y -1750 dans 1,5 s (avant : -1300, la limite prévue
                            pour les fuites ; le vrai plafond est vers -2000).
                            Combat 4 +57,2 s : A1 à y -1509 esquivait le
                            missile vers le bas ; combat 3 +83,5 s : A1 à
                            y -1227 perdait son côté « haut » et repartait en
                            sens inverse.
                          - ANTI : le même canon qui retire dans les 2 s après
                            la fin du côté tenu garde ce côté (« held volley »),
                            sauf s'il est bloqué ou mène vers un ennemi proche
                            ou un missile. Avant : nouveau choix à chaque tir.
                          - MDASH : sa ligne droite ne vise jamais à moins de
                            60° d'un canon qui tire dans les 1,5 s ; il prend la
                            ligne voisine la plus dégagée.
  1.21.5 (log 19:44 : un allié a perdu 19 % 1,3 s après avoir lancé un missile,
          sans missile ni obus ennemi près de lui ; ta demande : ne pas aller
          vers l'ennemi que son missile a verrouillé pendant un court moment) :
                          - garde OWNM : pendant 1,5 s après un lancement, le
                            cap de l'allié reste à 60° au moins de la direction
                            de la cible de ce missile (tourné au bord, du côté
                            où il penchait). Passe après toutes les règles,
                            esquives comprises ; seul le garde du sol passe
                            après. Ligne « OWNM 0x.. t ..: missile launched at
                            0x.. » à chaque lancement, étiquette OWNM dans
                            COURSE quand le garde agit.
  1.21.6 (log 20:16 : 1 allié perdu sur 4, obus alliés 29 % / toi 19 % ; 2 de
          tes corrections « pourquoi suit-il la trajectoire du missile ?? »,
          combat 1 +79,0 s et combat 2 +117,6 s, touchés 76 -> 60 % et 97 -> 77 %) :
                          - à y -1270..-1380, l'esquive MBEAM montait, mais le
                            sprint (LEVEL) aplatissait ce cap à l'horizontale
                            avec l'ancienne limite haute (-1300) : l'allié
                            filait dans l'axe du missile. LEVEL n'agit plus
                            pendant MBEAM, et le sprint, l'écart d'obus et la
                            sortie de missile utilisent la limite des esquives
                            (-1750, comme en 1.21.4).
                          - OWNM : 2 lancements vus, garde actif 12 fois.
  1.21.7 (log 20:32, 1 combat : 1 allié sorti à 68 % ; ta correction combat 1
          +26,9 s « sidestep classique et s'éloigne des autres ennemis. Erreur
          bidon ») :
                          - A1 à x -880 jugeait son côté gauche bloqué par le
                            bord (limite des fuites : 600 u du bord, donc
                            x < -900) et accélérait à droite. Les esquives
                            (ANTI, MBEAM) ne voient plus un bord comme bloquant
                            qu'à moins de 300 u de lui.
                          - correction +17,1 s (missile en ligne droite) : A1
                            avait les moteurs bloqués par la chaleur (795 à
                            1619°, 8 à 53 u/s) dans un coin, près du bord et du
                            sol : aucune esquive n'était possible. Pas changé.
  1.21.8 (log 20:48, 1 combat : 1 allié perdu sur 2, obus alliés 11 % / toi
          16 % ; tes 2 corrections) :
                          - +18,6 s « pas droit vers les missiles » : A1 collé
                            au mur droit (x 1460) ; MBEAM gardait le côté « loin
                            de l'ennemi » dans le mur (l'autre allait vers le
                            groupe), retirait le x et montait droit sur les
                            missiles. Un bord bloque vraiment, le groupe non :
                            MBEAM prend alors l'autre côté (raison « edge »).
                          - +80,8 s « il fallait monter » : la règle « clear »
                            d'ANTI mesurait la place jusqu'à un plafond à -1650
                            (290 u à y -1400) et descendait. Les esquives (ANTI
                            clear, lignes MDASH) comptent jusqu'au vrai plafond,
                            -2000.
  1.21.9 (même cas, combat 1 +18,6 s) :
                          - MBEAM, ta remarque « prends aussi en compte la
                            direction et où était le missile » : un nouveau côté
                            passe d'abord derrière la visée du missile (le côté
                            opposé à celui où son cap devance la ligne missile ->
                            allié, dès ~10° et 50 u/s ; raison « behind its
                            aim »), puis loin de l'ennemi, puis haut, puis
                            glissade. Bords et groupe restent des limites.
  1.22.0 (log 21:16 : 3 échecs sur 10, obus alliés 22 % / toi 16 % ; ta
          demande « il faut que l'allié cible l'ennemi le plus proche ») :
                          - la cible était le plus proche 53 % du temps, surtout
                            à cause du focus de hf_ally sur Z (ta touche pour
                            monter, 148 ordres ; mis à 0 dans ally.json) ; sans
                            focus, le jeu prenait le plus proche 77 % du temps.
                          - nouveau : chaque allié IA vise l'ennemi le plus
                            proche (fonction SetLink du jeu, octets vérifiés),
                            sauf navires à capturer ; cible gardée si à moins de
                            100 u de plus. Pas pour un allié qui se retire.
                            Réglage target_nearest (true). Ligne TARGET.
  1.22.1 (log 21:41, 7 combats : 2 échecs sur 14, obus alliés 13 % / toi 10 %,
          cible = le plus proche 89 % ; 1 missile touché, 100 -> 63 %) :
                          - le sprint sous missile (252 u/s, en montée vers
                            -1600) s'est arrêté « room » : sa place était
                            mesurée jusqu'à l'ancien plafond (-1650). Le
                            régulateur a freiné à 170 u/s et le missile a
                            touché. La place du sprint compte maintenant
                            jusqu'au vrai plafond (-2000).
  1.23.0 (ta demande : renommer le mod) :
                          - le mod s'appelle Elite Pilot. Fichier
                            hf_elite_pilot.dll (au lieu de hf_behavior.dll),
                            réglages Modloader\config\elite_pilot.json (copiés
                            une fois depuis behavior.json s'il n'existe pas),
                            lignes de log « hf_elite_pilot: ... ».
                          - l'ancienne hf_behavior.dll doit quitter le dossier
                            mods, sinon le mod tournerait deux fois.
                          - les réglages ci-dessous se mettent maintenant dans
                            elite_pilot.json (là où ce texte dit behavior.json).
  Ligne SPRINT (1.4) : à la fin de chaque sprint : début, raison (shot = tir,
                          missile, shot+missile), durée demandée (« cut (raison) » s'il a été
                          coupé, depuis 1.14.2), vitesse voulue et
                          celle du vaisseau, vitesse au début et maximale, moteurs
                          au début et au maximum. Dans la ligne de l'allié :
                          « SPRINT 260/vitesse voulue du vaisseau ».
  Ligne MSIDE (1.3, journal seulement) : environ 1 s avant l'arrivée du missile
                          verrouillé le plus proche (une fois par missile) :
                          distance, écart du vaisseau à la ligne du missile,
                          vitesse en travers (+ = il s'en écarte), où le
                          laisserait à l'impact une poussée pour s'écarter ou
                          pour traverser (+ = son côté actuel, - = l'autre
                          côté), et vers où mène son cap (+ = s'écarte). Sert à
                          décider sur des chiffres réels si l'allié doit parfois
                          finir de traverser plutôt que faire demi-tour : dans
                          le log du 29/11 01:21, 15 % des missiles qui visaient
                          un allié l'ont touché (toi 6 %), et dans ces coups il
                          allait vers la ligne du missile (-18 u/s en médiane ;
                          raté : +48 u/s). 38 % des pièces perdues par les
                          alliés l'ont été dans les 0,8 s après une fin de
                          missile.
  Missile lâché (1.0) : les missiles du jeu lâchent leur cible 0,3 à 1 s avant
                          le contact (vers 100 u du centre du vaisseau) et
                          continuent tout droit (lignes MEND du log du 28/11
                          16:25 : 24 fins sur 29). L'allié les oubliait aussitôt :
                          l'un a tourné et boosté dans le sens du missile qui
                          venait de le lâcher à 191 u, et l'a pris à 34 u de son
                          centre (-17 %). Maintenant, pendant 2 s, un missile
                          qui le visait reste une menace tant que sa ligne
                          droite passe à moins de la moitié de sa taille
                          + 150 u dans les 2 s : il est esquivé comme avant le
                          lâcher, du même côté. Toi, au lâcher, tu t'écartes de
                          la ligne du missile 10 fois sur 11 ; les alliés 9 sur
                          16, et les deux coups sont arrivés en allant vers
                          elle. Le log affiche « LOOSE n ».
  Anticipation du tir (0.67, pas de réglage) : pour chaque ennemi qui vise
                          l'allié, le mod lit dans combien de temps son prochain
                          obus peut partir (compteurs de cadence et de
                          rechargement de ses canons) et y ajoute le temps de vol
                          (distance / vitesse moyenne des obus ennemis mesurée en
                          combat). Si l'impact tomberait dans moins de 2 s,
                          l'allié glisse hors de la ligne de visée AVANT le tir,
                          dans le sens contraire de son mouvement latéral (le
                          tireur vise là où il allait) ; plus l'ennemi est
                          proche, plus il réagit tôt. Le log affiche
                          « PREFIRE t » (secondes avant l'impact prévu).
  Zigzag quand il est visé (0.67, SUPPRIMÉ en 1.8.0) : visé par un ennemi et sur
                          le même cap (à 20° près) à plus de 80 u/s depuis
                          1,5 s, l'allié balance sa trajectoire en travers de
                          son cap (40 % de la poussée), en changeant de sens
                          toutes les 2 à 3,5 s ; jamais vers un mur, le sol ou
                          au-dessus de y -1300. Le log affiche « WEAVE ».
  Garder l'élan (0.69, pas de réglage) — RETIRÉ en 0.90 (12 fois en 9 logs ;
                          le verrouillage LOCK tient maintenant la course) : : avec un missile verrouillé à moins
                          de 4 s, si l'allié file déjà à 80 u/s ou plus en
                          travers de sa trajectoire, un cap qui le ferait
                          repartir en arrière est remplacé par la direction où
                          il va déjà, tant qu'il a la place de continuer 1,5 s.
                          Le log affiche « ELAN ».
                          0.71 : seulement s'il traverse TOUS les missiles
                          verrouillés arrivant sous 4 s sans aller vers aucun
                          d'eux, jamais vers le groupe ennemi ni à moins de 800
                          unités d'un ennemi, et dans la dernière seconde
                          seulement s'il coupe déjà la trajectoire du missile à
                          60° ou plus (sinon le virage BREAK décide). Avant, un
                          allié avec 7 missiles sur lui a foncé droit dans les
                          lanceurs, contre son repli et son esquive.
  Virer au lieu de freiner (0.69, pas de réglage) : visé, sous les obus ou avec
                          un missile verrouillé, et à 80 u/s ou plus, un cap à
                          plus de 120° de son mouvement devient un virage à 90°
                          du côté demandé : un vaisseau lourd qui fait demi-tour
                          reste presque à l'arrêt ~2 s. Pas pour un obus en
                          plein centre ni pour le virage de dernière seconde.
                          Le log affiche « TURN ».
  Pas d'attaque avec un missile (0.69, pas de réglage) : avec un missile
                          verrouillé à moins de 4 s, plus de « passer sous la
                          cible » (BELOW) ni d'ENGAGE, même si le repli vient
                          de s'arrêter.
  En travers des missiles (0.68, pas de réglage) : tant que le missile
                          verrouillé le plus proche est à plus de 2 s, la part
                          du cap qui suit l'axe du missile (fuir droit devant
                          lui, ou foncer dessus) est tournée en travers de sa
                          trajectoire, du côté qui a le plus de place (un côté
                          où sont les ennemis compte 400 unités de moins). Un
                          missile qui doit virer perd de la vitesse et rate plus
                          souvent. Le log affiche « BEAM ».
                          0.69 : le côté choisi est gardé pendant toute la
                          poursuite (sauf s'il reste moins de 400 unités de
                          place), et BEAM s'applique aussi à BELOW.
                          0.73 : jamais le côté qui mène vers le groupe ennemi,
                          sauf si l'autre n'a plus 400 unités de place.
  Esquive engagée (0.68, pas de réglage) : une fois le sens de l'esquive
                          anti-missile choisi, l'allié le garde au moins 1,5 s.
                          Il ne change de côté que si un missile arrivant au
                          moins 0,7 s plus tôt le demande. Le log affiche
                          « MHOLD » quand le sens est maintenu.
                          0.72 : le côté est gardé pendant toute la salve (tant
                          qu'un missile arrive dans moins de 2 s, puis 1,5 s) ;
                          il ne change que si ce côté n'a plus 400 unités de
                          place, ou s'il mène vers un missile arrivant au moins
                          0,7 s plus tôt. L'esquive ne part plus vers un mur :
                          avec moins de 600 unités de ce côté et bien plus de
                          l'autre, elle passe de l'autre côté de la trajectoire
                          tant que le missile est encore à plus de 1,2 s.
                          0.88 : le côté gardé est lâché dès qu'il ne coupe plus
                          la trajectoire du missile le plus proche (moins de
                          30°) ; l'allié prend alors le côté recalculé. Le
                          maintien était présent dans 61 % des impacts de
                          missile, contre 23 % des esquives réussies. Le log
                          affiche « MREL » quand le côté est lâché.
  Verrouillage anti-missile (0.90, pas de réglage), copié sur le joueur : sur
                          301 missiles dans 9 logs, ceux qu'il a esquivés, il
                          les a finis à angle droit de leur trajectoire (sinus
                          0,82, contre 0,54 pour ceux qui l'ont touché), après
                          un seul virage net. Dès 2,5 s avant l'impact (avant :
                          1 s), le virage de dernière seconde prend toute la
                          course ; sa direction est choisie une fois (règles
                          ci-dessous : en travers, du côté où l'allié va, à plat
                          si possible) et gardée jusqu'au bout, sauf si elle
                          n'a plus 400 unités de place, mène au sol ou trop
                          haut, ou ne coupe plus la trajectoire du missile (30°
                          au moins). Un missile attendu plus d'1 s plus tôt ou
                          plus tard repart de zéro. Le boost attend toujours la
                          dernière 1,2 s. Le virage n'est pas lissé. Avec un
                          missile verrouillé, au-dessus de 80 u/s, le cap ne
                          s'écarte jamais de plus de 90° du mouvement (TURN ;
                          avant 120°). Le log affiche « LOCK » quand la
                          direction est gardée.
                          0.91 : la direction choisie ne va jamais vers le
                          groupe ennemi quand l'autre côté est libre (un allié
                          a viré droit sur les lanceurs à 300 unités et a été
                          détruit) ; avec un missile verrouillé, un cap trop
                          loin du mouvement n'est plus ramené à 90° mais à 60°
                          (90° chaque seconde, cumulés, faisaient faire
                          demi-tour à un allié lancé à 200 u/s).
                          0.93 : avec un missile verrouillé, même une grosse
                          salve d'obus ne fait plus faire demi-tour (avant, la
                          règle des 60° sautait sous les grosses salves : un
                          allié qui montait à 224 u/s s'est arrêté net sous 12
                          obus, et le missile l'a eu 2 s plus tard).
                          0.94 (simulation en boucle fermée, 1000 situations
                          dans l'arène, modèle de missile vérifié sur 41 vrais
                          missiles des logs) :
                          - le verrouillage commence à 3,5 s de l'impact
                            (avant 2,5 s) ;
                          - il garde son CÔTÉ, mais sa direction suit le
                            missile : à chaque image, en travers de sa
                            trajectoire du moment (avant, une direction fixe) ;
                          - il ne bascule plus du côté où l'allié va déjà :
                            ce côté-là fait croiser la trajectoire du missile ;
                          - il est en travers pur (avant, penché un peu vers
                            le missile).
                          Dans la simulation, au rayon de touche de 60 u, la
                          v0.93 se faisait toucher dans 61 % des cas, la v0.94
                          dans 7 %. Dans les logs : 0 touché sur 6 missiles
                          rencontrés en s'écartant de leur trajectoire, 5 sur 22
                          en la croisant. Le boost attend toujours la dernière
                          1,2 s. Le log affiche « LOCK~ » quand la direction
                          gardée a suivi le missile.
                          0.97 : la limite de 60° vaut aussi sous le feu, sans
                          missile : dès qu'un ennemi le vise ou que des obus
                          arrivent, au-dessus de 80 u/s, le cap ne s'écarte
                          jamais de plus de 60° du mouvement (avant : seulement
                          au-delà de 120°, ramené à 90°). Des virages de 90°
                          enchaînés finissaient en demi-tour, donc en arrêt :
                          sur 19 logs, un cap à plus de 90° du mouvement faisait
                          perdre 36 u/s en 2 s et laissait l'allié sous 80 u/s
                          dans 43 % des cas (11 % sous 30°) ; lent sous les
                          obus, il prenait 36,6 %/min, ~20 entre 80 et 200 u/s.
                          Toi : 15,5 %/min sous les obus, 15°/s de virage contre
                          22 pour les alliés. Restent libres : le cap de
                          l'esquive des obus (SWERVE), un freinage décidé, le
                          virage de dernière seconde (missile), un mur sans
                          place, et tout sous 80 u/s. Le log affiche « TURNF ».
  Virage de dernière seconde (0.67, pas de réglage) : un missile verrouillé à
                          moins d'1 s prend toute la poussée (son esquive
                          seule, avec le boost) ; avant, l'espace libre ou la
                          fuite la diluaient. Le log affiche « BREAK ».
                          0.68 : le virage est mis à plat (horizontal) s'il
                          croise encore bien la trajectoire du missile, sinon
                          penché à mi-chemin vers l'horizontale : le vaisseau
                          répond bien plus vite sur les côtés qu'en vertical.
                          Le log affiche alors « BREAK-H ».
                          0.72 : la mise à plat exige 600 unités de place de ce
                          côté (avant 350 : un allié a viré vers le mur).
                          0.88 : sans cette place de son côté, le virage part à
                          plat de l'AUTRE côté s'il y a la place, qu'il croise
                          encore la trajectoire du missile (30° au moins) et
                          qu'il ne mène pas vers le groupe ennemi. Un virage
                          vertical était présent dans 28 % des impacts, 5 % des
                          esquives ; le joueur esquive à gauche ou à droite. Le
                          log affiche « BREAK<> ».
                          0.73 : s'il file déjà à 80 u/s ou plus, des deux côtés
                          en travers du missile il prend celui qui va dans le
                          sens de sa course (sauf moins de 600 unités de place) :
                          un demi-tour dans la dernière seconde l'arrêtait net.
                          Le log affiche « BREAK>V ». Presque à l'arrêt (sous
                          60 u/s), ce virage commence 2 s avant l'impact au lieu
                          d'1 s : un vaisseau lourd arrêté a besoin de ce temps
                          pour se lancer.
                          0.77 (copié sur le joueur) : dans les 2 dernières
                          secondes, l'esquive d'un missile prend, des deux côtés
                          en travers de sa trajectoire, celui où l'allié va déjà
                          (dès 40 u/s ; BREAK>V aussi, avant 80), sauf vers le
                          groupe ennemi, un mur, le sol ou trop haut. Le boost
                          part dès 2,5 s avant l'impact (avant ~1,5 s) : le
                          joueur arrive sur un missile à ~165 u/s, les alliés à
                          100-137. 0.78 : la place exigée de ce côté est 600
                          unités plus 1 s de sa course (un allié à 120 u/s est
                          parti vers le mur avec 628 unités de place).
                          0.80 (d'après les commandes du joueur) : le boost
                          contre un missile ne part plus que dans la dernière
                          1,2 s (à 2,5 s, il était épuisé et en recharge au
                          moment de l'impact) ; l'esquive part en travers en
                          penchant un peu VERS le missile (le joueur le croise
                          presque de face), et garde son côté, celui où
                          l'allié va déjà, dès 2,5 s avant l'impact.
                          0.69 : aucune esquive anti-missile vers le haut dès que
                          la position prévue avec l'élan vertical dépasse
                          y -1300 ; et la sortie vers la zone de manœuvre
                          (DODGE>ROOM) ne remplace plus l'esquive quand cette
                          zone est du côté d'où vient le missile.
  Pas de coin avec un missile (0.67, pas de réglage) : dès qu'un missile est
                          verrouillé sur l'allié, à moins de 900 unités (0.68,
                          avant 600) d'un bord latéral, il est tiré vers le
                          milieu pour garder de la place pour esquiver. Poids 7
                          depuis 0.72 (avant 4, plus faible que la fuite). Le log affiche « MCENTER ».
  Écart sous les obus (0.90, pas de réglage), copié sur le joueur : sur 414
                          salves dans 9 logs, le joueur tourne d'environ 40° et
                          ACCÉLÈRE à travers la salve (108 -> 140 u/s), touché
                          13 % du temps ; les alliés tournaient de ~86° (orbite,
                          pas de côté) et ralentissaient (98 -> 63 u/s), touchés
                          19 % du temps. Pour chaque salve qui va toucher (sans
                          missile verrouillé sous 4 s, ni freinage dans les
                          1,5 s), l'allié essaie des caps à 0, 25, 45, 70 et 90°
                          de son mouvement, des deux côtés (sous 40 u/s : les 8
                          directions), chacun avec son accélération réelle et
                          les obus qui ralentissent et tombent comme dans le
                          jeu. Il prend celui où le moins d'obus le touchent,
                          puis jamais vers le groupe ennemi, puis le plus petit
                          virage ; il le garde 1 s tant qu'il reste aussi bon,
                          avec 400 unités de place au moins, jamais vers le sol
                          ni au-dessus de y -1300, et boost sous 120 u/s. Ce cap
                          prend toute la course. Il remplace l'orbite, l'essai
                          des cinq manœuvres (0.86, ACCEL) et le démarrage
                          (0.89, LAUNCH). Freiner ne passe que s'il bat tous les
                          caps. Le log affiche « SWERVE angle » (« SWERVE » seul
                          quand l'allié était presque à l'arrêt ou garde son cap).
                          0.91 (FPS) : l'écart simulait chaque cap contre TOUS
                          les obus en vol, à chaque image et pour chaque allié
                          (des millions de calculs par seconde). Maintenant :
                          seuls les obus qui peuvent passer à portée pendant les
                          2,5 s sont gardés (48 au plus), leur trajectoire est
                          calculée une seule fois, et la décision n'est refaite
                          que toutes les 0,1 s (le cap est réutilisé entre
                          deux).
  Freinage (0.74, pas de réglage) : à 60 u/s ou plus, chaque obus et roquette
                          en approche est vérifié deux fois : si l'allié
                          continue à sa vitesse, et s'il freine jusqu'à l'arrêt
                          (en 1,2 s). Un tireur vise devant sa cible : si des
                          obus le toucheraient en continuant mais aucun en
                          freinant, il freine franchement (poussée opposée à sa
                          vitesse, sans lissage). Pendant 1,5 s ensuite, rien ne
                          le relance (MOVE, UNSTUCK, ni le virage TURN). Jamais
                          avec un missile verrouillé arrivant sous 4 s (un
                          missile se guide sur un vaisseau qui s'arrête). Le log
                          affiche « BRAKE ».
                          0.86 (copié sur le joueur) : chaque salve est vérifiée
                          contre cinq manœuvres : continuer, accélérer dans le
                          sens de la course (avec boost), freiner, glisser d'un
                          côté ou de l'autre. Si accélérer évite au moins autant
                          d'obus que les autres, l'allié accélère (« ACCEL ») ;
                          freiner ne passe qu'en dernier. Sous les obus, le
                          joueur pousse dans le sens de sa course 41 % du temps
                          et monte à ~143 u/s ; les alliés tombaient à ~84.
  Démarrage sous les obus (0.89) — REMPLACÉ en 0.90 par l'écart (SWERVE) : : sous 60 u/s, avec des obus
                          qui arrivent (et aucun missile verrouillé sous 4 s, ni
                          freinage dans les 1,5 s), l'allié essaie 8 départs (les
                          4 côtés et les diagonales) avec son accélération réelle
                          et prend celui où le moins d'obus le touchent
                          (l'horizontale d'abord à égalité, puis le sens où il
                          glisse déjà), s'il en évite plus que rester sur place.
                          Il le garde 1,2 s (tant qu'il reste aussi bon), avec
                          400 unités de place au moins, jamais vers le sol ni
                          au-dessus de y -1300, et boost. Il remplace DODGE et
                          l'orbite pendant ce temps. Sous les obus, les alliés
                          étaient sous 60 u/s 27 % du temps (40 % de dégâts par
                          minute, contre 23-25 plus vite) ; le joueur 12 %. Le
                          log affiche « LAUNCH ».
  Orbite (0.66) — RETIRÉE en 0.90 (elle tournait toujours à 90° et les alliés
                          ralentissaient sous les obus ; l'écart SWERVE choisit
                          parmi tous les virages) : : quand les obus qui vont toucher viennent
                          presque tous du même côté (un seul tireur, à 30° près),
                          l'allié les esquive en tournant autour du tireur, à
                          distance constante, dans le sens CONTRAIRE de celui où
                          il tournait : le tireur vise là où il allait être.
                          Seulement s'il tournait à au moins 30 u/s ; jamais vers
                          un mur, le sol ou au-dessus de y -1300. Sinon (obus de
                          plusieurs côtés), l'esquive reste la sortie de la
                          ligne de l'obus. Le log affiche « ORBIT ».
                          0.81 : même s'il ne tournait pas encore (sous
                          30 u/s), il tourne autour du tireur, du côté qui a le
                          plus de place : sous les obus, le joueur tourne autour
                          de l'ennemi à ~96 u/s en gardant sa distance.
                          0.83 : la poussée de l'orbite ne descend jamais sous 6
                          (autant que l'espace libre), et sous 100 u/s l'allié
                          boost pendant l'orbite (sauf si un missile arrive dans
                          moins de 3 s) : les alliés tournaient à ~85 u/s, le
                          joueur à ~150, avec du boost 23 % du temps sous les
                          obus. 0.85 : le plancher de poussée est retiré (la
                          poussée du mod ne règle que la direction, pas la
                          vitesse) ; le boost en orbite reste. 0.86 : pas de
                          boost en orbite si un missile verrouillé arrive dans
                          moins de 4 s, pour le garder pour l'impact.
  Distance (0.90, pas de réglage), d'après le joueur : à moins de 400 unités
                          de l'ennemi le plus proche il prend 15,8 % de dégâts
                          par minute, entre 400 et 1100 environ 6 %, dans toutes
                          les situations. À moins de 450 unités de l'ennemi le
                          plus proche (la poussée « foule » laisse celui-là de
                          côté), l'allié est poussé à l'écart de lui (jusqu'à 6
                          au contact ; jamais vers le bas près du sol). Le log
                          affiche « CLOSE » dans le « top ».
  Approche (0.89, pas de réglage) : visé par 2 ennemis ou plus, à moins de
                          1600 unités du centre du groupe ennemi, un cap à moins
                          de ~37° du groupe est tourné à 60° de lui, du côté où
                          l'allié glisse déjà (sinon celui qui a le plus de
                          place) ; jamais pendant le virage anti-missile, un
                          freinage ou une accélération sous les obus. Deux alliés
                          avaient plongé 6 à 10 s droit sur trois tireurs et
                          perdu un tiers de leurs pièces d'un seul coup ; le
                          joueur entre haut et traverse à plat, loin. Le log
                          affiche « APPROACH ».
  Zigzag sous plusieurs viseurs (0.89, SUPPRIMÉ en 1.8.0) : visé par 2 ennemis
                          ou plus, le zigzag (WEAVE) dévie deux fois plus la
                          course (0.8 au lieu de 0.4) et change de côté toutes
                          les 1 à 2 s (au lieu de 2 à 3,5 s).
  Boost sous la foule (0.88, pas de réglage) : visé par 3 ennemis ou plus,
                          déjà à 60 u/s ou plus et avec sa course à moins de
                          45° de son mouvement (et la place devant), l'allié
                          boost dans ce sens. Jamais si un missile verrouillé
                          arrive dans moins de 4 s (le boost est gardé pour
                          l'impact). Le joueur boost 26 % du temps quand 3
                          ennemis le visent, les alliés jamais. Le log affiche
                          « CBOOST ».
  Toujours en mouvement (0.65, pas de réglage) : à moins de 2200 unités d'un
                          ennemi (hors sortie du combat), un allié qui va à
                          moins de 100 u/s pendant 1 s glisse sur le côté par
                          rapport à l'ennemi le plus proche, en changeant de
                          sens toutes les 2 à 3,5 s ; jamais vers un mur (moins
                          de 600 unités), le sol ou au-dessus de y -1300. Un
                          missile à moins de 2 s de l'impact passe avant. Sur
                          les derniers combats, les alliés étaient sous 80 u/s
                          un tiers du temps, mais dans plus de la moitié des
                          secondes avant un coup reçu. Le log affiche « MOVE ».
                          0.69 : il glisse du côté où il va déjà (dès 20 u/s) ;
                          l'alternance ne sert que quand il ne glisse pas encore
                          (il changeait de côté d'une seconde à l'autre).
                          0.76 : jamais du côté qui mène vers le groupe ennemi
                          (sauf si l'autre côté est bloqué).
                          0.77 : visé ou sous les obus, il est relancé dès qu'il
                          passe sous 140 u/s (100 sinon) : la vitesse est la
                          première défense du joueur contre les obus.
                          0.78 : 120 u/s au lieu de 140, et jamais pendant une
                          esquive d'obus (à 80 % de la poussée totale, il
                          annulait l'esquive : des alliés restaient à 4-40 u/s
                          sous 15 obus).
                          0.82 : coupé aussi dès qu'un missile verrouillé arrive
                          sous 4 s (avant 2 s : il poussait deux alliés contre
                          leur fuite, à 13-55 u/s, pendant l'approche) ; il
                          glisse d'abord du côté où va déjà la poussée
                          principale (fuite, espace libre) ; avec 3 tireurs ou
                          plus, il relance sous 140 u/s (le joueur, visé par 3,
                          décroche à ~146 u/s).
  Repli vers le centre (0.65, pas de réglage) : en repli, à moins de 600
                          unités d'un bord latéral, la fuite tire aussi vers le
                          milieu de l'arène, sauf si le groupe ennemi est juste
                          là (moins de 800 unités en x et 500 en y). La garde
                          des murs agit plus tôt : la poussée vers un bord
                          diminue dès 1100 unités et s'annule à 600 (avant :
                          1000 et 300). 35 % des dégâts étaient pris près d'un
                          bord. Le log affiche « CENTER ».
  Anti-surplace (0.63, pas de réglage) : en repli et sous le feu (obus en
                          approche ou ennemi qui le vise), un allié qui avance à
                          moins de 50 u/s pendant 1,5 s choisit une direction de
                          sortie (l'espace libre, sinon sa fuite, sinon à
                          l'opposé du groupe ennemi ; jamais vers le sol, le
                          plafond ou un bord) et la garde 2 s : au moins 80 % de
                          la poussée va dans ce sens, les esquives d'obus ne
                          peuvent plus que la décaler sur le côté (60 % au plus).
                          Seul un missile à moins de 2 s de l'impact passe avant.
                          Des esquives venues de tous les côtés s'annulaient : un
                          allié reculait à 20-40 u/s à 250 unités de trois
                          ennemis et a perdu 28 % de ses pièces en 4 s.
                          Le log affiche « UNSTUCK ».
  Esquive dans le sens du repli (0.59) : en repli, un obus qui passe près du
                          milieu du vaisseau est esquivé du côté où il fuit,
                          pour que les esquives n'annulent plus la fuite. Le
                          log affiche « FLEESIDE n ».
  Zigzag (0.58, SUPPRIMÉ en 1.8.0) : pendant une traversée (CROSS) ou une fuite sur le côté
                          (SIDEWAYS), le cap penche vers le haut puis vers le
                          bas (40 % de la poussée), chaque sens pendant 2 à
                          3,5 s au hasard : pas de longue ligne droite facile à
                          viser. Jamais vers le haut au-dessus de y -1300 ni
                          vers le bas près du sol ; une esquive urgente passe
                          avant. Le log affiche « WEAVE ».
  Log pour la simulation (0.92, avec player_log) : quatre fois par seconde, une
                          ligne « MTRACK » par missile ennemi qui vise le joueur
                          ou un allié (position, vitesse, vaisseau visé, son
                          centre et son rayon), pour retrouver la façon dont les
                          missiles se guident ; et une fois par partie, la table
                          des munitions du jeu (« AMMO » : nom, vitesse à la
                          sortie du canon). Rien ne change dans le comportement.
                          0.93 : les lignes MTRACK manquaient (le drapeau « tiré
                          par l'ennemi » vaut 0 sur les missiles) ; le camp est
                          maintenant pris sur le vaisseau visé.
                          0.98 : une ligne « STRACK » quatre fois par seconde,
                          avec tous les vaisseaux (P = toi, A = amis, E =
                          ennemis : position, vitesse, % de pièces) et chaque
                          obus ennemi à moins de 1200 u d'un vaisseau ami
                          (position, vitesse ; 60 au plus). Le visualiseur
                          (onglet « Combat réel ») s'en sert pour rejouer les
                          combats avec les obus. Les logs grossissent d'environ
                          1 Mo par 5 minutes de combat. Rien ne change dans le
                          comportement (le même que la 0.97).
                          0.99 : une ligne « MEND » à la fin de chaque missile
                          qui visait toi ou un allié (s'il était à moins de
                          400 u) : « GONE while locked » (il a disparu en le
                          visant encore : explosé ou abattu), « LET GO » (il
                          vole encore mais ne vise plus personne) ou
                          « SWITCHED » (il vise un autre vaisseau). Avec le
                          dernier état verrouillé (distance, temps restant,
                          angle par rapport à son nez, distance où passerait
                          sa ligne droite, vitesse du vaisseau en travers de
                          cette ligne, + = il s'en écarte), puis ce que fait le
                          missile pendant 0,8 s (passage le plus proche,
                          disparition) et les pièces avant / après. Les
                          missiles sont suivis dix fois par seconde. Rien ne
                          change dans le comportement.
  Log (0.90) : la ligne de chaque allié finit aussi par « nearest d » (l'ennemi
                          le plus proche) et, avec un missile verrouillé, par
                          « maxis x y » (l'axe de vol du missile le plus proche),
                          pour comparer avec le joueur.
  Force moteur (0.85) : la ligne de log de chaque allié finit par « thr a b » :
                          la force que l'IA du jeu demande à ses moteurs ce
                          tick (commandes 0x66 et 0x67, avant tout boost), pour
                          savoir si elle réduit ses gaz sous le feu.
  Vitesse (0.76) : la vitesse des vaisseaux est lue directement dans le moteur
                          physique (comme hf_ally), au lieu d'être recalculée à
                          partir des positions (moyenne sur ~0,5 s, en retard) :
                          BRAKE, ELAN, TURN, MOVE et le log du joueur réagissent
                          tout de suite. Si la valeur lue s'écarte trop de la
                          vitesse mesurée, le mod garde la mesure (une ligne
                          dans le log le signale).
  Le log (0.57) finit par « vel dx dy » : la vitesse réelle de l'allié depuis
  la ligne précédente (unités/s, y négatif = vers le haut), à comparer avec
  « final » pour voir s'il suit la direction donnée.
  ally_spacing_weight 0..10 (défaut 3) : écartement. Chaque allié IA est
                          repoussé de tout autre navire allié (le tien compris)
                          à moins de 700 unités, d'autant plus fort qu'ils sont
                          proches (une salve ne doit pas toucher les deux).
                          Le log affiche « SPACE d » (distance du plus proche).
                          0.95 (19 logs du 27-28/11) : à moins de 300 u d'un
                          autre navire ami, un allié prenait 2 à 4 fois plus de
                          dégâts, à nombre égal d'ennemis qui le visent (visé
                          par 2 ou plus : 19,2 %/min contre 7,3 à 300-500 u ;
                          visé par personne : 12,6 contre 1,6-3,1), et la
                          poussée d'écartement (~2 à 250 u) perdait contre
                          toutes les autres. Sous 350 u, une poussée forte
                          s'ajoute : 0 à 350 u, 12 à 150 u et moins (« SPREAD »
                          dans le log). Sous les obus, l'esquive (SWERVE) classe
                          après les autres, à nombre d'obus égal, les caps qui
                          l'amèneraient à moins de 300 u d'un navire ami dans
                          la seconde.
                          0 = off (les deux)
  Lissage (pas de réglage) : un vaisseau lourd ne suit pas une poussée qui
                          change de direction à chaque image, il zigzague.
                          La poussée de ce mod tourne vers sa nouvelle valeur
                          en environ 0,5 s. Les esquives de dernière seconde
                          (missile sur le point de toucher, obus droit sur le
                          vaisseau) restent immédiates.
  Esquive dans sa direction (pas de réglage) : pour sortir de la trajectoire
                          d'un obus ou d'une roquette (pas d'un missile guidé,
                          qui suit un déplacement régulier : contre lui, seul
                          un écart brusque de côté marche), tout déplacement qui la
                          traverse suffit. Si la direction où l'allié va déjà
                          (la zone de manœuvre, sinon le point d'espace libre,
                          sinon la direction de l'IA du jeu) croise cette
                          trajectoire à au moins 30° et part du même côté que
                          l'esquive (à moins de 60° d'elle), il esquive en
                          accélérant dans cette direction au lieu de partir
                          de côté. Sinon, esquive de côté comme avant. Le log
                          affiche « ALONG n » (menaces esquivées ainsi).
  Chargeurs vides (pas de réglage) : un ennemi dont toutes les armes sont vides
                          et en train de recharger n'est plus une menace
                          (pas de fuite, de visée à esquiver, de « entre deux
                          ennemis », etc.) jusqu'à ce qu'une arme ait de
                          nouveau un coup chargé. Les obus déjà tirés sont
                          toujours esquivés. Le log l'affiche dans
                          « enemies near N (+M reloading) ».
  Le repli s'affiche « FALLBACK » dans le log et à l'écran (avant « RETREAT »),
  pour ne pas le confondre avec LEAVING (quitter la bataille).
  Fuite sur le côté (pas de réglage) : pendant un repli, si l'allié IA est
                          bas (sous y -800) et que la position moyenne des
                          ennemis est plus de 250 unités au-dessus de lui, toute
                          sa fuite part à gauche ou à droite, à l'opposé du
                          groupe (de l'autre côté s'il reste moins de 400
                          unités jusqu'au bord). Fuir un groupe qui est
                          au-dessus voulait dire plonger vers le sol. Pareil en
                          haut : au-dessus de y -1300 avec les ennemis plus de
                          250 unités en dessous, la fuite part sur le côté au
                          lieu de monter au plafond, et elle redescend un peu
                          (15 % de la fuite à y -1300, jusqu'à 60 % à y -1750)
                          pour ne pas rester au-dessus des ennemis ni collé au
                          plafond (0.44). Pendant cette fuite,
                          « espace libre » est coupé et la sortie de flanc ne
                          peut plus le pousser vers le sol ou le plafond.
                          Le log affiche « SIDEWAYS ».
                          Depuis 0.45, la place se mesure jusqu'au vrai bord
                          (x ±1500), la glissade le long d'un mur (SLIDE) ne
                          commence qu'à x ±1150 (avant : dès x ±850), et le
                          point d'espace libre reste actif pendant SIDEWAYS et
                          SLIDE si la ligne droite pour y aller reste à 600
                          unités de chaque ennemi et à plus de 300 unités
                          au-dessus (ou en dessous) du groupe, du même côté
                          que l'allié (« OPEN … SAFE » dans le log).
  missile_room_weight 0..10 (défaut 3) : place pour esquiver. Dès qu'un
                          missile guidé est accroché à l'allié IA, même de loin,
                          il se dirige vers la zone de manœuvre (y -800 à
                          -1400, |x| < 1000), à pleine force 300 unités hors de
                          la zone, pour pouvoir casser sa trajectoire dans tous
                          les sens. En échange, l'altitude minimale est plus
                          basse (y -150). Pendant un repli avec un missile
                          accroché, la fuite directe compte moitié pour laisser
                          cette règle agir. Si l'esquive d'un missile
                          l'éloignerait de la zone (vers un coin), elle part
                          vers la zone à la place, avec la même force, et avec
                          un coup de boost dès que le missile est à moins de
                          3 s (« DODGE>ROOM » dans le log). Le log affiche
                          « ROOM ». 0 = off
  dodge_boost 1..4        (défaut 2) : coup de boost moteur pendant une esquive
                          d'urgence (missile accroché à moins de ~1,5 s de
                          l'impact, ou obus qui va toucher en plein) ; 1 = off
  dodge_boost_seconds     (défaut 1, avant 0.6) : durée d'un coup de boost
  dodge_boost_cooldown    (défaut 1, avant 2) : temps minimum entre deux coups
                          de boost
  Boost plus souvent (0.95, pas de réglage) :
                          - sous le feu (visé par au moins un ennemi, ou des
                            obus qui arrivent), s'il va déjà dans le sens de son
                            cap, sous 260 u/s et jamais vers le groupe ennemi,
                            l'allié booste dans son mouvement (avant : seulement
                            visé par 3 ou plus). Au-dessus de ~225 u/s, la visée
                            des canons ennemis se trompe : sous les obus, tu as
                            pris 10,5-11,7 %/min sous 225 u/s, 2,2 entre 225 et
                            260, 0 au-dessus. Le log affiche « FBOOST » (et
                            « CBOOST » quand 3 ennemis ou plus le visent).
                          - l'esquive des obus booste jusqu'à 180 u/s (avant
                            120).
  Température des moteurs (0.95, pas de réglage) : un moteur chauffe à chaque
                          instant selon le carré de sa poussée (un boost x2
                          chauffe 4 fois plus vite). Il prend feu à 400° et sa
                          poussée est coupée 3 s à 500°. L'allié :
                          - ne lance plus de boost à partir de 300° ;
                          - arrête un boost en cours à 350° ;
                          - à partir de 370°, réduit sa poussée à 75 % (il
                            chauffe alors à 56 %) jusqu'à redescendre sous
                            320°. Le log affiche « temp » (le moteur le plus
                            chaud) et « CALM » quand il se calme.
                          0.96 (log du 28/11 14:56 et 19 logs) : les feux sans
                          aucun dégât reçu suivaient un boost dans 64 % des cas
                          (une fenêtre de 3 s n'en contient un que 18 % du
                          temps). Le boost doublait la poussée que l'IA demande
                          déjà : souvent 1,5, donc 3,0, et le moteur chauffait
                          ~9 fois plus vite. La température lue suit la chaleur
                          avec retard (200 -> 700° d'une seconde à l'autre).
                          Désormais :
                          - le boost monte la poussée à 1,6 au plus (jamais
                            moins que ce que l'IA demande), soit au pire 2,6
                            fois la chauffe à pleine poussée ;
                          - pas de boost à partir de 200° (avant 300), arrêt
                            à 300° (avant 350) ;
                          - « se calmer » plafonne la poussée à 1,0 au lieu de
                            tout réduire de 25 % (l'allié garde sa vitesse
                            normale), et jamais pendant un incendie (la chaleur
                            vient alors du feu, pas des moteurs).
  dodge_boost_min_twr     (défaut 2) : TWR stratégique minimum pour booster
                          (même règle que hf_ai : trop lourd = pas de boost)
  Bords de l'arène (fixe) : au-delà de x = ±1150 et au-dessus de y = -1750,
                          l'allié est repoussé vers l'intérieur. Les esquives
                          d'urgence (missiles, obus) partent toujours vers le
                          haut près du sol, vers le bas près du plafond et vers
                          l'intérieur près d'un bord.
  ai_reload_stock         true/false (défaut true depuis 1.38.17) : true = la
                          modification de recharge de hf_ai (reload_rate_ally /
                          reload_rate_ai de hf_ai.json) est annulée : tous les
                          vaisseaux pilotés par l'IA, alliés comme ennemis, rechargent
                          à la vitesse du jeu de base (1,0 ; ton vaisseau 1,75).
                          false = la modification de hf_ai s'applique.
  target_nearest          true/false (défaut true, 1.22.0) : chaque allié IA
                          vise l'ennemi le plus proche (jamais un navire à
                          capturer). Il garde sa cible si elle est à moins de
                          100 u de plus que le plus proche. false = choix du jeu.
  ally_ignore_burning     true/false (défaut true, 1.38.63) : l'allié ne prend pas
                          pour cible un ennemi en incendie (réservoir en feu)
                          tant qu'il en reste un autre (les navires qui n'ont que
                          du 37 mm ne comptent pas, 1.38.94).
  dodge_ignore_neighbours true/false (défaut true, 1.38.64) : pendant l'esquive d'un
                          missile, l'allié ne se laisse plus dévier par les vaisseaux
                          voisins, sauf s'il va en percuter un.
  shot_by_calibre         true/false (défaut true, 1.38.67) : esquive des obus selon le
                          calibre, avec l'instant de tir de chaque canon. Remplace
                          shot_steady_reverse.
  ally_salvo_approach     true/false (défaut true, 1.38.69) : chargeurs pleins et
                          aucun tir ennemi imminent, l'allié s'approche de sa cible
                          pour sa salve ; il recharge plus loin. Depuis 1.38.70, ses
                          AK-100 gardent aussi leurs obus au-delà de 700 unités.
  ally_decoy              true/false (défaut true, 1.38.73) : les alliés blindés
                          s'approchent de certains ennemis pour attirer leur feu.
  ally_rocket_reload_attack
                          true/false (défaut true, 1.38.80) : les alliés attaquent un
                          lance-roquettes pendant qu'il recharge.
  ally_weak_side          true/false (défaut true, 1.38.81) : l'allié lâche sa salve
                          du côté le moins blindé de sa cible.
  ally_clear_guns         true/false (défaut true, 1.38.97) : l'allié se décale quand
                          sa coque bouche le tir de ses plus gros canons.
  ally_ignore_light       true/false (défaut true, 1.38.8) : l'allié ne prend pas
                          pour cible un ennemi qui n'a que des canons du plus petit
                          calibre (37 mm, MDL_CANNON_30_6), tant qu'il reste un autre
                          ennemi. Il esquive quand même ses obus.
  ai_player_durability    true/false (défaut true, 1.38.24) : tous les vaisseaux IA,
                          alliés et ennemis, encaissent comme le tien (dégâts x 0,6,
                          chaleur des explosions x 0,5, selon la difficulté).
                          ally_damage_taken s'y ajoute : le laisser à 1.
  missile_full_damage     true/false (défaut true, 1.38.54) : l'explosion d'un
                          missile ignore ce x 0,6 sur tous les vaisseaux, le tien
                          compris (il faut ai_player_durability true).
                          false = missiles réduits comme le reste par ce x 0,6.
  all_damage_taken        nombre (défaut 0.8, 1.38.52) : en combat, tous les
                          vaisseaux (le tien, alliés, ennemis) prennent ce facteur
                          de dégâts, en plus des autres. Inchangés : dégâts des
                          missiles (1.38.53), résistance des missiles,
                          atterrissages, chaleur et incendies. 1 = comme avant.
  combat_fuel_use         nombre (défaut 0.8, 1.38.52) : en combat, tous les
                          vaisseaux consomment ce facteur de carburant. Carte et
                          atterrissages : inchangés. 1 = comme avant.
  ally_gap_seconds        secondes (défaut 0.5, 1.38.27) entre deux alliés qui
                          entrent en combat, au lieu des 3 s de hf_ally. Changé
                          en mémoire, son fichier reste intact. 3 = hf_ally.
  ally_chevron            true/false (défaut true, 1.38.18) : un petit chevron fin
                          sous chaque vaisseau ami remplace l'étoile du jeu
                          (recolorée par hf_ally). false = l'étoile revient.
  ally_aim_lines          true/false (défaut false, 1.38.23) : false = les lignes de
                          visée que le jeu trace avant un tir sont cachées sur les
                          vaisseaux amis ; celles des ennemis restent. true = le jeu.
  missile_cross           true/false (défaut true, 1.38.41) : quand sa ligne et
                          celle du missile se croisent, l'allié accélère à fond
                          en travers au lieu de garder sa vitesse.
  slow_ally_distance      (défaut 600, 1.38.43) : distance que les alliés Standard
                          trop lourds pour esquiver les obus gardent avec les
                          ennemis, sans dépasser la portée de leurs canons.
                          0 = comme avant.
  heavy_loaded_distance   (défaut 1000, 1.38.50) : distance que les alliés Standard
                          sans canon de 180 mm gardent avec un ennemi dont les
                          180 mm sont chargés ou presque. 0 = comme avant.
                          Depuis la 1.38.74, seulement s'il a du proximity fuse.
  missile_flee            true/false (défaut true, 1.38.39) : quand il ne peut
                          pas couper la route du missile, l'allié fuit à
                          l'opposé avec une traînée de flares.
  missile_dip             true/false (défaut true, 1.38.35) : face à un missile
                          seul, l'allié descend un peu, puis remonte franchement
                          2 s avant son arrivée.
  missile_beam            true/false (défaut true, 1.14.3) : true = les alliés
                          esquivent un missile à ta façon (MBEAM : de travers à la
                          ligne du missile dès 3 s avant l'impact). false = les
                          anciennes règles (MDASH, beam, cassures).
  over_top_armor_max      0 à 1 (défaut 0.25, 1.15.0) : OVER ne vise qu'un
                          ennemi dont le dessus est couvert d'armure à moins de
                          cette part (0.25 = 25 % des colonnes du navire ont une
                          plaque comme pièce la plus haute).
  heavy_calibre_key       nombre (défaut 25, 1.15.0) : clé de calibre du jeu des
                          canons de 180 mm. Un ennemi qui en porte est tenu à
                          800 u, sans UNDER ni OVER près de lui. Depuis la
                          1.38.20, un allié Standard tient vraiment cette
                          distance (HEAVYHOLD) et ne fonce plus dessus (STRIKE).
                          Depuis la 1.38.74, seulement s'il a du proximity fuse.
                          0 = règle coupée.
  big_guns_ak100_min      (défaut 4, 1.38.56) : un allié avec un canon de 180 mm vise
                          avant tout un ennemi qui a au moins ce nombre d'AK-100 en
                          état. 0 = non. Demande big_guns_big_targets true.
  big_guns_big_targets    true/false (défaut true, refait en 1.38.22) : un allié
                          qui a un canon de cette clé (180 mm) en état vise
                          l'ennemi qui a le plus de pièces, avec tous ses
                          canons. Si un ennemi est à moins de 450 u, il vise le
                          plus proche, jusqu'à ce qu'il soit à plus de 550 u.
                          false = le plus proche, comme les autres alliés.
  special_ammo_armor      nombre (défaut 10, 1.38.48) : un allié ne tire sa
                          munition spéciale que sur la cible qui convient :
                          perforant à partir de tant de plaques de blindage,
                          proximité en dessous. Sinon, obus normaux.
                          0 = règle coupée.
  light_bombers           true/false (défaut true, 1.38.25) : un allié qui a des
                          bombes et aucun canon au-dessus de 37 mm vise l'ennemi
                          qui a le plus de plaques de blindage (sinon le plus
                          gros), ceux posés au sol d'abord, et quitte le combat
                          une fois ses bombes parties.
  light_guns_vs_missiles  true/false (défaut true, 1.38.30) : quand un missile
                          suit un allié, ses 37 mm gardent leurs obus, puis
                          tirent dessus en petites rafales une fois proche.
  light_gun_missile_distance  distance de tir (défaut 500), plus la taille du
                          vaisseau.
  light_gun_missile_burst obus par rafale et par canon (défaut 8, sur 50).
  light_gun_far_distance  distance de tir sur les missiles des autres (défaut
                          1200, 1.38.34) quand aucun missile ne suit l'allié
                          et qu'il n'a que des 37 mm. 0 = pas de tir lointain.
  light_gun_far_burst     obus par rafale et par canon à cette distance
                          (défaut 20). 16 obus restent dans chaque chargeur.
  guns_own_missiles       true/false (défaut true, 1.38.30) : un allié ne tire
                          pas sur un missile qui ne le suit pas, sauf s'il n'a
                          que des 37 mm et si aucun ami n'est dans la ligne de
                          tir (1.38.31). Il ne tire sur les missiles qu'au
                          37 mm ou en obus proximity (1.38.92).
  sprint_own_missiles     true/false (défaut true, 1.16.0) : un allié ne lance
                          ses Sprint que sur un missile qui le poursuit
                          (SPRINTHOLD).
  override_hf_ai_evade    true/false (défaut true, 0.62) : avec
                          "ai_flares": { "allies": true } dans hf_ai.json, hf_ai
                          prend le pilotage d'un allié pendant ~3 s quand un
                          missile se verrouille sur lui (esquive, panique,
                          tonneau), et le fait presque toujours monter. Avec ce
                          réglage, ce mod remet sa propre direction juste après
                          hf_ai (sans toucher à hf_ai ni à ses points
                          d'accroche) : l'allié garde les leurres de hf_ai, mais
                          c'est ce mod qui pilote. Les tactiques de hf_ai (esquive
                          de visée, plongée) et les ennemis ne changent pas. Le
                          log affiche « HFAI-EVADE » quand c'est arrivé dans la
                          dernière seconde. false = hf_ai pilote ses esquives.
                          Depuis 0.64 : pendant ces esquives, hf_ai oriente aussi
                          les moteurs et leurs pivots dans sa direction, à x2.
                          Ces commandes moteur sont remises à celles de ce mod
                          (sans toucher aux points d'accroche de hf_ai ni de
                          hf_ally).
  override_hf_ai_tactics  true/false (défaut true, 0.64) : même chose pour les
                          tactiques de hf_ai sur les alliés (bloc "tactics" de
                          hf_ai.json, "allies": true) :
                          - refus de plongée (dive_over / dive_under) : hf_ai
                            sortait l'allié de sous l'ennemi 0,3 s après que ce
                            mod l'y avait placé (position offensive) ;
                          - esquive de visée (aim_*) : doublon de l'esquive
                            AIM de ce mod, qui tient compte des murs, du
                            plafond, du sol et de la fuite ; les deux pouvaient
                            partir de côtés opposés.
                          La direction et les commandes moteur (ruée x2) de ce
                          mod sont remises. Les ennemis gardent ces tactiques.
                          Le log affiche « HFAI-DIVE » ou « HFAI-AIM » (et
                          « HFAI-EVADE » pour les esquives de missiles).
  debug_log               true/false : une ligne par seconde et par vaisseau
                          dans le log (ennemis proches, visées, missiles, obus
                          entrants, poussée)
  debug_overlay           true/false (défaut false) : affichage en direct
                          pendant le combat, sous chaque allié IA :
                          ligne 1 : état (COMBAT / FALLBACK = repli /
                            LEAVING = quitte la bataille), pièces,
                            fuite sur le côté (SIDEWAYS, SLIDE, CORNER), FIRE,
                            et la poussée totale de ce mod ;
                          ligne 2 : les 3 règles qui le poussent le plus et
                            leur force (rouge = fuite, orange = esquive,
                            cyan = placement) ; « stock AI » si aucune ;
                          ligne 3 : missiles accrochés (secondes avant
                            impact), obus entrants, ennemis qui rechargent.
                          Une flèche en pointillés part du vaisseau dans la
                          direction où il va vraiment (IA du jeu + ce mod),
                          de la couleur de la règle la plus forte. Un
                          marqueur jaune montre le point visé quand une règle
                          en donne un (OPEN, ROOM). Masqué avec le HUD.
                          Allégé en v0.35 (moins de points, texte recalculé
                          10 fois par seconde) ; s'il ralentit encore le jeu,
                          mettre false.
  molot_fire_control      true/false (défaut true, 1.16.1) : les canons D-80
                          (130 mm) des alliés IA suivent la même règle que
                          l'AK-100 ci-dessous (mêmes distances), sans la réserve
                          de chargeur.
  ak100_fire_control      true/false (défaut true, 0.84) : les canons de 100 mm
                          (AK-100, « CANNON 2x100mm », MDL_CANNON_100…) des
                          alliés IA espacent leurs tirs selon la distance de
                          leur cible : cadence normale jusqu'à ak100_near,
                          intervalle entre deux coups multiplié par
                          ak100_max_factor à partir de ak100_far, et entre les
                          deux en proportion. Le chargeur se vide donc moins
                          vite de loin, où la plupart des obus ratent, et reste
                          plein pour le combat rapproché. Seuls les alliés IA
                          sont concernés. La cible est l'ennemi que leurs
                          canons visent (sinon le plus proche).
                          0.85 : comme un humain sur la gâchette, les tirs
                          partent en courtes rafales suivies d'une pause pour
                          ajuster la visée : jusqu'à 5 coups à bout portant, 1
                          ou 2 de loin, chaque intervalle un peu aléatoire
                          (±10 % dans la rafale, ±20 % sur la pause). En
                          moyenne, la cadence reste celle décrite ci-dessus.
  ak100_near              distance (défaut 500, 0.87 ; avant 700) sous laquelle
                          la cadence est normale.
  ak100_far               distance (défaut 1600, 0.87 ; avant 2500) à partir de
                          laquelle l'intervalle est multiplié par
                          ak100_max_factor.
  ak100_max_factor        multiplicateur maximal de l'intervalle entre deux
                          tirs (défaut 5, 0.87 ; avant 3 ; de 1 à 10). Les
                          alliés tirent surtout entre 780 et 1470 unités : à
                          1100 unités, l'intervalle passe de x1,4 à x3,2.
  ak100_reserve           part du chargeur gardée pour le combat rapproché
                          (défaut 0.4, 0.87 ; 0 = pas de réserve) : au-delà de
                          ak100_reserve_distance, le canon cesse de tirer quand
                          il lui reste moins de 40 % de ses obus, et reprend
                          quand le rechargement les a remontés ou que la cible
                          se rapproche.
  ak100_reserve_distance  distance (défaut 1000) au-delà de laquelle la réserve
                          est gardée.
  player_log              true/false (défaut false depuis 1.38.17, 0.75) : quatre lignes par
                          seconde sur le vaisseau du JOUEUR (« PLAYER » dans le
                          log), pour analyser ses bonnes manœuvres : position,
                          vitesse, pièces ; obus qui le toucheraient s'il
                          continue (on), s'il reste sur place (still), s'il
                          freine (brake), le premier (temps, direction, marge
                          s'il restait sur place ou freinait) ; missiles
                          verrouillés (le premier : temps, distance, axe) ;
                          ennemis qui le visent et arrivée de leur prochain
                          obus ; ennemi le plus proche. Ne change aucun
                          comportement. Écrit tant qu'un vaisseau IA vole.
                          0.79 : chaque ligne donne aussi les commandes du
                          joueur (« move x y » : direction demandée, « keys
                          ULDR », « roll QE », boost, tir 1/2, leurres, bombe),
                          et les obus sont prédits avec la gravité et le
                          freinage du jeu (comme le marqueur de hf_ally).
                          0.81 : et tous les ennemis (« foes x,y,distance », « ,A »
                          quand il vise le joueur), les 6 plus proches.
                          Mettre false une fois l'analyse finie.
  sprite_standard         image du bouton en Standard (défaut "order_unset")
  sprite_artillery        image du bouton en Artillerie (défaut "order_bombing_on")
  sprite_artillery_file   fichier image du bouton en Artillerie, depuis le dossier du jeu
                          (défaut "Media\\Elite_Pilots\\artillery.png") ; vide ou
                          absent = sprite_artillery
  sprite_standard_file    pareil pour le bouton Standard (défaut
                          "Media\\Elite_Pilots\\standard.png") ; vide ou
                          absent = sprite_standard
  sprite_brawler / sprite_brawler_file  pareil pour le bouton Bagarreur (défauts
                          "order_support_on" et "Media\\Elite_Pilots\\brawler.png")
  button_offset_x/y       décale les boutons (unités écran, y vers le bas)
  require_hf_ai           true/false (défaut false depuis 1.28.4) : true = le jeu se
                          ferme avec un message si hf_ai n'est pas chargé

Points d'accroche (aucun n'est utilisé par hf_ai ou hf_ally) :
  0x140063230  AiShipTick, stockage de la distance de combat
  0x140064a1c  AiShipTick, somme des vecteurs de pilotage (éloignement des ennemis)
  0x140065709  AiShipTick, commandes moteur (coup de boost ; optionnel : en
               cas de conflit seul le boost est désactivé)
  0x1400554b3  Part_Tick, lecture de la durée de l'image avant le décompte du
               rechargement (8 octets, juste avant l'accroche de hf_ai en
               0x1400554bb, qui n'est pas touchée ; optionnel : en cas de
               conflit seule la recharge du jeu de base est désactivée)
  0x1401a8ec2  FrameFunc, appel de SomethingInputTask (mise à jour des boutons)
  0x14012d168  GUI::_HandleClick, appel de ClickFunc (clics sur nos boutons)
  0x1402a0785  BattleHud_DrawCombatMarkers, fin de la passe (contrôle du
               cookie de pile) : dessin de debug_overlay (optionnel : en cas
               de conflit seul l'affichage est désactivé ; hf_ally accroche
               l'appel de toute la passe en 0x14029a8c1, un autre endroit)

Le code de création des boutons est adapté de hf_ally (precombat.rs),
licence MIT, Copyright (c) 2026 mxtrnhf.

Repli (Artillerie et Standard) : ce n'est PAS quitter la bataille. Le vaisseau
prend temporairement ses distances (distance de combat au maximum, tout ennemi
à moins de 3000 unités le repousse, esquives des visées et missiles actives),
reste dans la zone de combat, puis revient se battre quand la pression est
retombée sous la moitié du seuil.

1.23.1 (14/12, boucle de tests automatique, log 22:42, 15 combats en 1.23.0) : échecs alliés 17 / 30, touchés A 18 % / P 17 %.
Missiles : 13 touchés sur 78 chez les alliés. Les missiles arrivent d'en haut (lancés vers y -1900). Esquive MBEAM vers
le bas : touché 7 fois sur 38 ; vers le haut : 2 sur 30. À l'arrivée du missile, un vaisseau qui descend est touché
9 / 39 (toi 7 / 36), un vaisseau qui monte 1 / 27 (toi 2 / 24).
Changement : un côté MBEAM neuf ou de salve qui pointe nettement vers le bas (composante verticale > 0,5,
MBEAM_DOWN_MAX) prend l'autre côté s'il est libre. Ligne MBEAM : (not down).
Résultat (log 22:59, 15 combats) : missiles sur les alliés 3 touchés sur 72 (avant 13 / 78), toi 7 / 64 ; échecs
15 / 30 (feu 8, détruits 5, dégâts 2) ; obus A 19 % / P 15 %. Gardé.

1.23.2 (14/12, boucle automatique, logs 22:42 + 22:59) : sous GGUARD (canon proche qui va tirer), les alliés
prenaient 30 % des obus proches à 83 u/s, contre 18 % à 112 u/s le reste du temps (même temps de vol). Le bord du
cône évité suivait le cap demandé et pouvait retourner l'allié contre sa glissade. Maintenant le bord suit la
glissade réelle en travers de la ligne du canon (dès 40 u/s, CLOSE_GUN_SLIDE), sinon le cap comme avant.
Résultat (log 23:15, 15 combats) : échecs 13 / 30 (feu 7, dégâts 6, aucun détruit) ; obus A 17 % / P 15 % ; missiles
A 3 / 91. Sous GGUARD rien n'a changé (28 %, 83 u/s) : le ralentissement vient d'avant. Gardé (sans effet prouvé).

1.23.3 (14/12, log 23:15) : 31 des 44 débuts de GGUARD arrivent pendant une esquive de missile MBEAM dont le côté
pointait vers un canon proche prêt à tirer. Pour MBEAM, un côté à moins de 60° de ce canon compte maintenant comme
bloqué (comme le groupe ennemi) : l'autre côté est pris s'il est libre.
Résultats 1.23.3 (logs 23:32 et 23:48, 2 x 15 combats) : échecs 10 / 30 puis 14 / 30 (40 % sur 60, contre 57 % en
1.23.0) ; obus A 17 % puis 13 % (toi 15 %) ; missiles sur les alliés 11 touchés sur 153 (7 %, toi 15 / 157).
Gardé. Les débuts de GGUARD pendant MBEAM tombent de 31 à 8.

1.23.4 (15/12, logs 23:15-23:48) : sous GGUARD (canon à moins de 450 u qui va tirer), les alliés comme toi en pilote
auto prennent 26 % des obus, même à 121 u/s : un cap à 60° du canon s'en rapproche encore à mi-vitesse. Le cap
final reste maintenant à 90° du canon (CLOSE_GUN_GUARD_DEG) : il ne s'en rapproche plus. Le blocage de MBEAM vers
un canon proche reste à 60°.
Résultat 1.23.4 (log 00:05, 15 combats) : échecs 16 / 30, missiles sur les alliés 12 / 91, GGUARD toujours 32 %. Pire.

1.23.5 (15/12) : retour à 60° pour GGUARD (même comportement que 1.23.3).

1.23.6 (15/12, ta demande : rendre la règle relative) : l'esquive de missile MBEAM ne refuse plus « le bas » en dur.
Elle refuse un côté qui part nettement dans la direction point de lancement du missile -> vaisseau (plus de 0,5),
quelle que soit l'orientation : ennemis au-dessus -> pas vers le bas (comme 1.23.1), ennemis en dessous -> pas vers le haut.
Point de lancement = première position vue du missile. S'il est inconnu, l'ancienne règle « pas vers le bas » s'applique.
Ligne MBEAM : (not away). Pas encore compilé ni testé.

1.24.0 (15/12, ta demande après la boucle de la nuit) : moteur symétrique des alliés. Dans le jeu (Engine_ApplyThrustForce),
un moteur à 500° se bloque 3 s ; sur un vaisseau IA, le moteur placé en miroir (de l'autre côté de la coque, à moins
de 3 unités) s'arrête aussi pendant ces 3 s. Ton vaisseau n'a pas cette règle : il ne perd que le moteur chaud.
Nuit du 14/12 : 84 des 86 blocages suivent un coup reçu, ils couvrent 29 % des obus proches des alliés (touchés 21-26 %
contre 14-17 % moteurs libres), et les derniers missiles touchent des alliés moteurs bloqués entre 22 et 72 u/s.
Nouveau réglage "ally_mirror_engines" (false par défaut) : true = les alliés IA gardent leur moteur symétrique, comme
toi. Les ennemis gardent la règle du jeu. Ligne de log : MIRROR (au plus une toutes les 5 s par allié) quand un allié
pousse avec un moteur bloqué. Contient 1.23.6. Pas encore testé.

Résultat 1.24.0 (log 15/12 09:35, 15 combats en autotest, mais 1 seul allié par combat : un clic « Add » a raté) :
échecs 7 / 15 (détruits 3, dégâts 2, feu 2) ; obus A 21 % / P 15 % ; missiles A 11 / 60, P 10 / 101. Pas comparable
aux séries de la nuit (2 alliés). Vitesse moteur bloqué : A 95 u/s, P 95 (nuit : A 90-101, P 85-92) : l'arrêt du
moteur symétrique ne ralentissait déjà pas plus les alliés que toi. Pas d'effet visible.

1.24.1 (15/12) : la ligne MIRROR s'écrivait à chaque appel (2137 lignes au 1er combat) au lieu d'une toutes les 5 s
par allié. Corrigé (log seulement).

Résultat 1.24.1 (log 15/12 09:56, 30 combats en autotest, 2 alliés vérifiés) : échecs 31 / 60 (52 %, la nuit 43 %) :
dégâts 13, feu 10, détruits 8 ; obus A 19 % / P 18 % (nuit 15 / 15) ; missiles sur les alliés 18 / 166 (11 %, nuit
14 / 229 = 6 %), toi 16 / 143. Moteur bloqué : A 12 % du temps à 94 u/s, P 11 % à 96 (pareil que la nuit).
Cause trouvée : la règle relative de 1.23.6 ne se déclenchait presque jamais (« not away » 2 fois en 30 combats, contre
33-43 « not down » par 15 combats avant). Le côté d'esquive est perpendiculaire à la ligne missile -> vaisseau, qui
part justement du point de lancement : sa part « en s'éloignant du lancement » restait proche de 0. Le gain de 1.23.1
sur les missiles était donc perdu. L'effet du moteur symétrique reste non mesuré (mélangé à ce bug).

1.24.2 (15/12) : règle MBEAM relative corrigée, en vertical : si le missile a été lancé plus haut que le vaisseau (au
moins 100 u, MBEAM_ORIGIN_DY), pas d'esquive nettement vers le bas ; lancé plus bas, pas nettement vers le haut ; même
hauteur ou point inconnu : pas vers le bas, comme 1.23.1. En Combat_test (ennemis au-dessus) ça redonne 1.23.1.
Ligne MBEAM : (not away) ou (not down).

Résultat 1.24.2 (logs 15/12 10:39 + 10:45, 30 combats, 2 alliés ; le jeu s'est figé une fois après le 5e combat dans
Battle_DeployFromReserve, fonction du jeu, relancé) : échecs 27 / 60 (45 %) ; obus A 16 % / P 16 % ; missiles sur les
alliés 27 / 124 (22 %, nuit 6 %), toi 19 / 159. Moteurs libres : alliés touchés par 18 % des missiles (nuit 3 %).
46 des 61 changements « not away » ont envoyé l'allié vers le bas : le point de lancement retenu était sous lui. Et
les missiles passent plus souvent sous leur cible qu'au-dessus : « lancé d'en haut » n'explique pas pourquoi la règle
« pas vers le bas » de 1.23.1 marchait. Moteur symétrique : aucun gain mesurable (vitesse moteur bloqué inchangée).

1.24.3 (15/12, ta demande) : retour à la règle « pas vers le bas » de 1.23.1 (un côté d'esquive MBEAM qui descend
nettement, composante verticale > 0,5, prend l'autre côté s'il est libre). La version relative au point de lancement
(1.23.6 / 1.24.2) est retirée : elle envoyait les alliés vers le bas et les missiles les touchaient 3 fois plus.
Le moteur symétrique (ally_mirror_engines) reste comme tu l'as réglé. Ligne MBEAM : (not down).

Résultat 1.24.3 (log 15/12 11:59, 30 combats, 2 alliés) : échecs 21 / 60 (35 %, nuit 43 %) : dégâts 10, feu 6, détruits 5 ;
obus A 18 % / P 16 % ; missiles sur les alliés 11 / 170 (6 %, comme la nuit), toi 8 / 130. « not down » 67 fois.
Missiles avec un moteur bloqué : alliés 6 / 47 (nuit 8 / 54) : le moteur symétrique ne change rien de net.

1.25.0 (15/12, ta demande) : nouveau réglage standard_min_standoff (défaut 0 = distance du jeu). Les alliés Standard
gardent au moins cette distance avec leur cible (jamais plus de 85 % de la portée de leurs armes). Base : 4 séries
(14-15/12), les alliés perdent 14-15 parties par minute entre 450 et 750 u de l'ennemi le plus proche, 6 entre 750 et
1200 u ; ils passent 31 % du temps sous 750 u. Distance du jeu : 35 % de la portée, 1000 u au plus. Testé à 800.
Ligne au démarrage : STANDOFF Standard allies' minimum stand-off 800.

Résultat 1.25.0 à 800 (log 15/12 12:43, 30 combats, 2 alliés) : aucun effet sur la distance réelle (alliés à plus
de 750 u 58 % du temps, 59 % en 1.24.3) : les autres règles (esquives, ALIGN, AWAY...) décident de la position, pas
la distance du jeu. Échecs 30 / 60 (50 %), missiles sur les alliés 27 / 169 : bruit ou pire. Réglage remis à 0 dans
ta config (= comportement 1.24.3).

1.25.1 (15/12, ta demande : pourquoi STRIKE ne part jamais ?) : log seulement, aucun changement de comportement.
Ligne STRIKEWHY toutes les 20 s de jeu (avec debug_log) : pour chaque image et chaque allié, la première condition
de STRIKE qui a manqué (en retraite, missile, obus attendu, ennemi trop loin / trop près, canons de l'ennemi prêts,
dont « certains rechargent »), et « ok ». Hypothèse : un canon qui a encore des obus compte comme prêt dès son court
délai entre deux coups, donc la moitié des canons à 2 s ou plus n'arrive que si leurs magasins sont vides.

Résultat 1.25.1 (log 15/12 13:36, 30 combats de référence, réglage à 0 = comportement 1.24.3, image 1 sur 8) :
échecs 30 / 60 (50 %) ; obus A 19 % / P 14 % ; missiles sur les alliés 20 / 194. Avec la série 11:59, la référence
sur 60 combats : échecs 51 / 120 (42 %), missiles alliés 31 / 364 (9 %). Le 35 % de 11:59 était une bonne série ;
la 1.25.0 à 800 (50 %, 27 / 169) n'est pas nettement pire. STRIKE : jamais « ok » ; sur 153 000 cas où seuls les
canons bloquaient, pas un canon ennemi à 2 s ou plus de son tir : le jeu recharge obus par obus, la condition est
impossible. Image 1 sur 8 : combats en 32 s réelles au lieu de 41 pour le même temps de jeu (série 23 min au lieu de 27).

1.25.2 (15/12, ta demande : mesurer le rythme de tir des ennemis avant de corriger STRIKE) : log seulement. Ligne
ENEMYGUNS toutes les 60 s de jeu (avec debug_log) : temps entre deux tirs d'un même canon ennemi, minuterie après un
tir, obus en magasin au plus ; et pour chaque salve (la moitié des canons d'un ennemi ou plus en 0,5 s), le temps
avant qu'un de ses canons puisse retirer, puis la moitié. Classes : <0,25 <0,5 <1 <1,5 <2 <3 >=3 s.

Résultat 1.25.2 (log 15/12 14:42, 30 combats, 2 alliés) : échecs 30 / 60 (50 %). Ennemis du test : canons de 57 mm
et de 30 mm, jusqu'à 50 obus en magasin. 15 600 tirs : 89 % à moins de 0,25 s du coup précédent du même canon, 5 %
entre 0,25 et 0,5 s, 4 % après une pause de 3 s ou plus. Après une salve (4 760), un canon est de nouveau prêt en
moins de 0,25 s dans 93 % des cas, la moitié des canons dans 88 %. Contre ces ennemis, il n'existe pas de moment
« vient de tirer, désarmé » : STRIKE ne peut pas marcher sur ce critère.

1.26.0 (15/12, ta demande) : nouvelle règle STRIKE. L'ancienne attendait que l'ennemi recharge, ce qui n'arrive
jamais (canons prêts en moins de 0,25 s). Maintenant : l'ennemi le plus proche entre 200 et 900 u, sa cible n'est pas
l'allié, ses canons pointent à 45° ou plus de l'allié, personne ne vise l'allié, pas d'obus attendu dans 1,5 s, pas de
missile -> cap droit sur lui à pleine poussée. Arrêt dès qu'il prend l'allié pour cible, que sa visée revient à moins
de 25°, qu'un autre ennemi vise l'allié, qu'un obus ou un missile arrive, ou à moins de 200 u.
Lignes : STRIKE start (distance, angle de sa visée, santé) et STRIKE end (raison, durée, distance, santé avant /
après) ; STRIKEWHY compte les refus (aimed at, targets us, aim close...).

Résultat 1.26.0 (log 15/12 16:03, 15 combats sur 30, arrêtés à ta demande) : échecs 13 / 30 (43 %, référence 42 %) ;
obus A 16 % / P 18 %. STRIKE part enfin : 188 fois, mais courte (médiane 1,5 s) ; fin surtout parce qu'un ennemi vise
l'allié (101 / 186) ou qu'un obus arrive (48). L'allié ne se rapproche pas (distance à la fin médiane +80 u) ; dégâts
pendant STRIKE quasi nuls (12 points de santé en tout). Effet sur les échecs : aucun visible.

1.26.1 (15/12, tes deux demandes) :
- STRIKE continue quand un ennemi vise l'allié de loin : une fois l'attaque lancée, seul un ennemi qui le vise à
  moins de 600 u l'arrête (l'ennemi attaqué lui-même : visée à moins de 25°, comme avant). Pour démarrer, toujours
  personne ne doit le viser. La ligne STRIKE end n'est plus écrite au combat suivant (attaque oubliée après 1 s
  sans mise à jour).
- AK-100 en salve (nouveau réglage ak100_volley, true) : tous les AK-100 d'un allié tirent ensemble, comme ton clic
  gauche. Rafales et espacement selon la distance sont gardés, mais par vaisseau et non plus par canon : le premier
  canon qui tire ouvre la salve, ceux qui tirent dans les 0,1 s la rejoignent, les autres attendent la salve
  suivante. Lignes : « AK-100 volley: first volley » au premier tir, et la ligne AK-100 fire control compte les
  salves et les canons qui les ont rejointes.
Résultat 1.26.1 (log 15/12 16:37, 30 combats, 3 vaisseaux) : échecs 20 / 60 (33 %, référence 42 %) ; obus
  alliés 18 % / toi (IA) 20 % ; missiles alliés 18 / 160. 7018 salves AK-100, 2168 canons les ont rejointes.
  STRIKE : 382 attaques, 1,8 s en médiane ; elles finissent surtout quand l'ennemi attaqué prend l'allié pour cible
  (117) ou va tirer (114), presque plus à cause d'un tireur lointain (13).

1.26.2 (15/12, log seulement, ton « oui, version log ») : analyse des 18 missiles qui ont touché un allié dans le
  log 16:37. À l'impact l'allié glissait à 58 u/s en travers (107 quand il esquive) ; avant 56 % des impacts il a
  perdu au moins 60 u/s dans les 2 dernières secondes (13 % des esquives) alors que ses moteurs poussaient presque
  à fond. Ni une inversion de côté (salve : 12° en médiane), ni un côté contre le glissement. Nouvelle ligne MENG
  (debug_log), toutes les 0,1 s pendant MBEAM : cap final, vitesse (le long du cap / en travers), accélération
  mesurée (le long / en travers, gravité comprise), poussée, les 6 commandes moteur laissées par le mod, chaleur,
  blocage, sprint. Aucun changement de comportement.
Résultat 1.26.2 (log 15/12 17:11, 30 combats, même comportement que 1.26.1) : échecs 29 / 60 (48 %, contre 33 %
  avec le même code à 16:37 : l'écart entre deux séries est donc énorme) ; missiles alliés 14 / 181 (8 %), toi (IA) 18 / 126 (14 %) : l'écart de 16:37 s'est inversé. MENG : pendant
  MBEAM les moteurs poussent bien vers le cap (accélération le long du cap +55 u/s² avant un impact, +60 avant une
  esquive) ; la perte de vitesse avant l'impact ne revient que 4 fois sur 14 (26 / 164 esquives). Quand elle arrive,
  c'est un demi-tour : le côté MBEAM part à l'opposé de la vitesse, le vaisseau passe par zéro. Aucun défaut moteur.

1.27.0 (15/12, ta demande : retraite quand l'allié n'a plus de caisse de munitions) : nouveau réglage
  leave_without_ammo_boxes (true). Un allié IA qui avait au moins une pièce caisse de munitions (MDL_AMMO ou
  MDL_AMMO_02, celles du Stereo) et n'en a plus aucune quitte le combat, comme pour les dégâts ou le feu sans
  extincteur. Un vaisseau construit sans caisse n'est jamais concerné. Les caisses sont recomptées chaque seconde.
  Ligne de log (toujours écrite) : « LEAVING 0x... : no ammo box left (N% of its parts) ». Comme les autres
  retraites, elle compte comme un échec dans rapport.py.

1.27.1 (15/12, ta demande) : les salves simultanées de la 1.26.1 aussi pour le D-80 (130 mm), nouveau réglage
  molot_volley (true). Les canons de 130 mm d'un allié tirent ensemble, avec leur propre rythme (ils ne se calent pas
  sur les AK-100 du même vaisseau). Ligne au premier tir : « AK-100 volley: first volley ..., all its 130 mm guns
  fire together » (avec debug_log).

1.27.2 (15/12, ta demande) : log seulement. Chaque obus ennemi de la ligne STRACK porte maintenant le vaisseau qui
  l'a tiré (5e champ, même adresse que dans « ships » ; 0 = inconnu). Le jeu le garde dans l'obus. shells.py
  l'utilise à la place de sa supposition (champ shooter_logged). Le simulateur lit toujours ces logs (il ignore ce
  champ pour l'instant).

1.27.3 (16/12, boucle de nuit, itération 1) : les alliés reculent devant l'ennemi le plus proche dès 600 u (avant :
  450 u), et la même distance sert pour le côté « loin de lui » des esquives. Raison (test de 23:19, 44 combats) : un
  obus tiré à moins de 450 u touche 37 % du temps (18 % entre 450 et 750 u), et entre 450 et 600 u un allié perd
  15 % de ses pièces par minute contre 8 % entre 600 et 750 u.

1.27.4 (16/12, boucle de nuit, itération 2) : le recul devant l'ennemi le plus proche pousse deux fois plus fort
  (poids 12 au lieu de 6). Raison : avec 1.27.3 les obus touchent moins les alliés (17,0 % au lieu de 18,9 %), mais
  ils passent toujours autant de temps à moins de 450 u de l'ennemi. Les logs de test notent aussi quels vaisseaux
  amis brûlent (ligne FIRES), pour séparer les dégâts du feu des autres.

1.27.5 (16/12, boucle de nuit, itération 3) : le recul devant l'ennemi le plus proche revient au poids 6 (le poids 12
  de 1.27.4 a fait remonter les obus reçus de 17,0 % à 18,1 %). Et le sprint pour esquiver un missile n'est plus coupé
  parce que sa direction pointe vers le groupe ennemi, seulement s'il y a un ennemi proche droit devant (comme pour
  les obus). Raison (591 missiles sur des alliés) : plus de la moitié de ces sprints étaient coupés, et un missile
  touche un allié sous 100 u/s 19 % du temps, entre 150 et 200 u/s 4 %.

1.27.6 (16/12, boucle de nuit, itération 4) : retour au sprint anti-missile d'avant 1.27.5 (pas de gain mesuré :
  missiles reçus 12 %, 11 à 15 % avant). Le comportement est celui de 1.27.3 (recul dès 600 u), testé sur 60 combats
  pour confirmer son gain.

1.27.7 (16/12, boucle de nuit, itération 5) : le recul devant l'ennemi le plus proche recommence à 450 u, comme en
  1.27.2. Le test de 1.27.6 sur 60 combats n'a pas confirmé de gain avec 600 u (obus reçus 18 %, comme avant). Seul
  reste de la nuit : la ligne FIRES dans les logs de test (vaisseaux amis en feu).

1.27.8 (16/12, log seulement, aucun changement de pilotage) : nouvelle ligne SPRINTNO (avec debug_log). Elle est écrite
  au plus 4 fois par seconde et par allié quand un missile verrouillé arrive dans moins de 3 s et qu'aucun sprint ne
  tourne, avec la raison : coupé (foes, room, ground, high, hot, locked, no course), leaving, no dodge, no why (rien
  ne demandait de sprint), asked (demandé mais pas lancé), ou une autre demande (shot, threat, strike). Raison
  (6 tests de la nuit, 3 400 missiles suivis avec tools\missiles.py) : les alliés esquivent les missiles aussi bien
  que toi (7,2 % touchés contre 8,4 %), mais un missile à moins de 600 u touche 19 % du temps sans sprint, 1 % avec.
  Un sprint coupé avant de démarrer ne laissait aucune trace dans les logs.

1.28.0 (16/12, ta méthode d'esquive des obus) : quatre réglages, tous neutres par défaut (= comportement 1.27).
  Base : 65 000 obus proches des tests du 15-16/12. L'ennemi vise là où le vaisseau serait en gardant sa vitesse
  d'environ 1,25 s avant le tir ; à moins de 25 u de ce point 51 % de touchés, à 50-100 u 16 %, au-delà de 100 u
  1 à 5 %. Dans 21 à 27 % des cas la poussée d'esquive s'inversait entre la visée et l'impact (18-23 % de touchés
  contre 12-15 % quand elle tenait).
  - shot_reverse_lead (défaut 1.25) : combien de secondes avant le tir l'allié choisit son côté (l'inversion contre
    sa glissade). Avant, il garde sa glissade en travers (COURSE : rule SLIDE, anti keep slide). Toi : 0,5.
  - (retiré en 1.38.68) shot_same_line_keep (défaut false) : un autre vaisseau qui tire à moins de 30° de la ligne du côté tenu ne fait
    plus rechoisir le côté (avant : tout autre tireur le faisait).
  - (retiré en 1.38.68) shot_recross (défaut false) : pendant la rafale, si les 3 derniers obus du même tireur passent de plus en plus
    près (le dernier à moins de 80 u) : avec le sprint en cours, moteurs libres et sous 220 u/s, un boost ; sinon
    une seule inversion à travers la ligne de tir, tenue jusqu'à la fin de la rafale (au moins 1 s). Ligne RECROSS
    (speed up / reverse asked / reversed).
  - (retiré en 1.38.68) shot_pre_slide (défaut false) : un canon qui vise l'allié et tire dans 1,25 à 2,5 s : glissade en travers de sa
    ligne, sans sprint ni boost (moitié du cap), dans le sens de la glissade, sinon loin d'un ennemi proche, sinon
    du côté le plus dégagé (anti pre-slide).

1.28.1 (16/12) : suppression de PREFIRE, l'ancienne esquive d'obus de la 0.67, remplacée depuis la 1.1 par ANTI. Elle ne
  poussait plus (seulement si anticipate_shots était à false) ; elle n'apparaît plus dans le log (tags « PREFIRE t »,
  top) ni dans l'overlay. Pilotage inchangé.

1.28.2 (16/12) : suppression de NOOK (la poussée en diagonale hors des coins, v0.26). Dans 78 % des cas où elle
  décidait, EDGE (bords et plafond) poussait déjà dans le même sens ; elle ne décidait que 0,4 % du temps. Le sol
  reste couvert par LOW et la garde du sol ; la grille des points dégagés (OPEN) évite toujours les coins.

1.28.3 (16/12) : nouveau réglage, coupé par défaut (pilotage inchangé), pas encore testé.
  - (retiré en 1.38.68) shot_locked_reverse (défaut false) : quand un moteur de l'allié est bloqué (surchauffe) et qu'il glisse en travers
    d'un tir qui arrive, le côté choisi est toujours l'inversion contre sa glissade, au lieu du côté de la rafale
    précédente, de sa route ou d'un côté plus dégagé. Exceptions : ce côté est bloqué (mur, sol, plafond) ou mène vers
    un missile ou un ennemi proche. Log : anti « locked reverse ». Logs du 16/12 : moteur bloqué, 28 % des obus
    proches touchent (16 % moteurs libres) ; l'inversion y touche 12 %, garder la même vitesse 44 %.

1.28.4 (16/12) - icône Artillerie
  - Le bouton de profil en Artillerie montrait l'icône bombardier du jeu (order_bombing_on), qui ne
    correspond pas au mode. Il montre maintenant un réticule dessiné dans le style des icônes d'ordres
    du jeu (53 x 53, cercle blanc).
  - L'image est un fichier livré avec le mod : Modloader\config\elite_pilot_artillery.png. Le jeu la
    charge lui-même (même fonction que ses propres sprites, en mode fichier) ; ses fichiers ne sont
    pas modifiés.
  - Nouveau réglage sprite_artillery_file (défaut "Modloader\\config\\elite_pilot_artillery.png").
    Fichier absent ou qui ne se charge pas : le bouton garde sprite_artillery (l'ancienne icône),
    avec une ligne dans le log.
  - hf_ai devient facultatif : require_hf_ai passe à false par défaut. Le mod n'appelle aucune fonction
    de hf_ai ; sans lui, les alliés restent pilotés par ce mod et les ennemis reprennent l'IA du jeu.
    Le log l'indique (« hf_ai not loaded »). Avant : le jeu se fermait avec un message. true garde
    l'ancien comportement (ta config garde true).

1.29.0 (16/12) - le mod s'appelle Elite Pilots
  - Nouveau nom : Elite Pilots. Fichier hf_elite_pilots.dll (au lieu de hf_elite_pilot.dll),
    réglages Modloader\config\elite_pilots.json, image Modloader\config\elite_pilots_artillery.png,
    lignes de log « hf_elite_pilots: ... ». Le dépôt GitHub devient Stereosourcil/elite-pilots.
  - Mise à jour depuis Elite Pilot : retirer l'ancien hf_elite_pilot.dll du dossier mods (sinon les
    deux se chargent). Au premier lancement, elite_pilot.json est copié dans elite_pilots.json (ou
    behavior.json s'il n'y a que lui), avec le chemin de l'image mis au nouveau nom. L'ancien fichier
    reste là, il n'est plus lu.
  - Outils (rapport.py, deep.py, missiles.py, autotest.ps1, iterate.ps1) et simulateur : lisent les
    trois noms (hf_behavior, hf_elite_pilot, hf_elite_pilots). Aucun changement de comportement.

1.30.0 (16/12) - pas de demi-tour trop tard contre un missile, flares en salves
  - Log 22:04, combat 2 (22:06:58) : A1 glissait à 145 u/s en travers du missile. À 2,97 s,
    MBEAM a choisi l'autre côté (« behind its aim ») : l'allié a freiné 185 -> 63 u/s et a été
    touché presque à l'arrêt (32 u/s), 100 -> 69 %, puis il est parti. Les flares n'y étaient
    pour rien : le missile était déjà pointé sur lui (« straight pass 12 »).
  - MBEAM : un nouveau côté qui inverse la glissade n'est pris que si le demi-tour finit avant
    le missile, soit 2 x vitesse / 110 + 0,5 s (s'arrêter puis repartir aussi vite dans l'autre
    sens). Sinon l'allié garde sa glissade, sauf si un bord la bloque. Log : MBEAM ... (too late
    to turn).
  - Flares en salves (« garder les flares pour les suivants », « smartfire les flares »). Avant :
    dès 5 s sous deux missiles, à la cadence des lanceurs (A1 en a vidé 28 sur 100 en 1 s sur un
    missile qu'il esquivait déjà). Maintenant, chaque missile verrouillé à moins de 4 s est
    esquivable si l'allié traverse sa ligne à flare_dodge_speed (100 u/s) ou plus et qu'il arrive
    au moins 1 s après le précédent. Le premier qui ne l'est pas déclenche une salve :
    flare_volley (8) flares par missile arrivant dans la seconde qui suit (40 au plus), tirée
    jusqu'à 1,5 s de l'impact, puis plus rien pour ces missiles. Hors salve, tant qu'un missile
    est verrouillé, tous les lanceurs sont bloqués, y compris les flares de hf_ai (données
    seulement, comme en 1.17.1). Les flares sont ainsi gardées pour les missiles qui en ont
    besoin. Log : FLAREVOLLEY (missile, vitesse en travers, missiles avec lui, esquivables
    avant, flares voulues).
  - La règle 1.16.2 (un missile + deux canons qui visent = flares) n'existe plus : un missile
    qu'on traverse à 100 u/s est esquivé sans flares, canons ou pas.
  - Ligne de mire (LINEFIRE, correction combat 2 +33,5 s : « il aurait dû savoir qu'il était sur
    la ligne de mire »). A2 était à 215 u de la ligne d'une longue rafale tirée sur toi, 360 u
    derrière toi, et les obus ratés arrivaient sur lui. Un canon dont la cible est un vaisseau ami
    placé devant l'allié (au moins 100 u plus près du canon), et dont la ligne de visée passe
    près de l'allié, compte maintenant comme un canon qui le vise : son tir est prévu et esquivé
    comme d'habitude, sans côté imposé. Avant, ce tir n'était prévu que si la ligne passait à
    moins de 160 u. Log : tag LINEFIRE n.
  - Nouveaux réglages flare_volley et flare_dodge_speed (ajoutés à ta config).

1.30.1 (16/12) - ISOLATED : vers l'ennemi au chemin le moins exposé
  - Correction combat 2 +53,5 s (log 22:04) : « il y a une ouverture, je me serais mis là pour
    sortir du bord et m'approcher de la cible isolée E5 en restant peu exposé ». La règle des
    800 u avait pris l'ennemi en bas à droite : A2 descendait le long du bord droit vers lui, et
    1 à 3 canons le visaient aussitôt. CROWD n'y était pour rien.
  - Quand rien ne vise l'allié (pas de canon, de tir prévu ni de missile), il va vers l'ennemi
    dont le chemin en ligne droite est le moins exposé, et plus seulement vers un ennemi à 800 u
    des autres. Exposition d'un chemin : chaque canon ennemi armé (la cible comprise) dont la
    ligne de visée passe près du chemin (tolérance et portée de l'esquive, 9 points le long du
    chemin) compte 1 ; un chemin le long d'un bord (au-delà de x 1150, à moins de 45° de la
    verticale) ou du sol compte 0,5 de plus. À égalité, le plus proche.
  - La cible est gardée au moins 2 s, puis tant que son chemin ne dépasse pas le meilleur de
    plus de 0,5. L'approche s'arrête toujours à 900 u (le STRIKE peut alors partir).
  - Log : ISOLATED allié -> ennemi | path exposure | candidats (exposition, distance).

1.31.0 (17/12) - Visée corrigée entre les tirs, chargeur vidé une fois au but
  - Demande : « plus l'allié tire, plus il est précis. Comme un humain qui ajuste sa visée
    entre chaque tir », et « à courte/moyenne portée, l'allié fait quelques tirs pour ajuster
    sa visée, et s'il fait mouche, il vide son chargeur ».
  - Le jeu (AiWeaponController 0x14007a8d0) vise avec une avance : vitesse de la cible mélangée
    à celle d'il y a ~1,25 s. Il n'apprend rien des obus ratés. Le smartfire ne réglait que le
    rythme.
  - AIMFIX (aimfix.rs) : chaque obus d'un allié IA est suivi par rapport à la cible de son
    vaisseau. Au plus près, on note de combien il passe à côté, en travers de la ligne de tir
    (ou, s'il disparaît en arrivant sur la cible, où il allait : une touche). Le point visé
    suivant est décalé à l'opposé de l'erreur moyenne (les derniers obus comptent plus, 6
    gardés) : rien avant le 1er obus observé, puis 50 %, 60 %, 70 %, et 80 % dès le 4e
    (aim_learning_max). Jamais plus de 150 u. La série repart à zéro au changement de cible ou
    après 3 s sans obus observé ; si la cible a tourné de plus de 60° depuis le dernier obus,
    la correction est divisée par deux.
  - Accroche à 0x14007b8ad (après le calcul du point visé, octets vérifiés) : seuls les alliés
    IA sont décalés, ennemis et joueur jamais. Ni hf_ai ni hf_ally n'y touchent.
  - DUMP (firecontrol.rs) : dès qu'un obus touche la cible à moins de 1000 u
    (dump_on_hit_range), les AK-100 / D-80 de l'allié tirent à la cadence normale (plus de
    pause de visée ni d'attente de salve) jusqu'à vider leur chargeur, changer de cible ou
    sortir de portée. Au-delà, le smartfire habituel (rafales courtes) sert aux tirs de réglage.
  - Log (debug_log) : AIMFIX allié -> cible | n° d'obus, écart, correction suivante ; DUMP
    start / DUMP end (cible changée, hors de portée, chargeurs vides).

1.31.1 (17/12) - MBEAM : côté testé ennemi par ennemi, virage au lieu du demi-tour
  - Correction de Stereosourcil, log 17:35 combat 3 +8,7 s (A2) : « il aurait dû continuer son
    sens de glissade en faisant un virage, pas un demi-tour serré », « il se dirige proche d'un
    ennemi ». Deux missiles à ~3 s, A2 montait à droite à 134 u/s presque droit sur eux
    (glissade -2 u/s). Le côté haut-gauche a été écarté parce qu'il pointait vers le centre
    des 3 ennemis (un espace vide entre eux) ; le côté bas-droit filait sur un ennemi à 458 u.
    Cap pris pile en travers : 133 -> 80 u/s en 0,8 s.
  - Côté écarté désormais si la trajectoire de ce côté (vitesse actuelle + 110 u/s² en travers,
    tous les 0,25 s sur 2,5 s) passe à moins de 400 u d'un ennemi et plus près qu'aujourd'hui
    (de 50 u). Le test du centre du groupe est supprimé. Log : raison « enemy close » (était
    « enemy group »).
  - À 100 u/s ou plus, le cap MBEAM reste à 60° au plus de la vitesse, tourné vers le côté
    choisi (jamais à moins de 30° du missile) : recalculé à chaque tick, il fait un virage qui
    garde la vitesse. Dernière seconde inchangée (penché vers le missile).

1.32.0 (17/12) - SHELLTAP : petits coups de boost contre l'obus qui arrive
  - Demande : « pendant la glissade, quand je sens que les obus vont me toucher, j'ajuste
    toujours en faisant des petits coups de boost ».
  - Mesure sur les parties réelles du 12 au 17/12 (sans autotest) : avec un obus ennemi qui
    passe à moins de 100 u dans la demi-seconde, Stereosourcil boostait 25 % du temps, les
    alliés 14 % (hors danger 11 / 5,5 %). Sur 1 790 de ses boosts dans ces moments : 54 % en
    travers de l'obus dans le sens de sa glissade, 19 % en travers sans glisser, 18 % à
    contresens, 8 % le long de la ligne. Le boost des alliés dure 1 s puis 1 s d'attente, et
    ne réagit pas à un obus déjà en vol de cette façon.
  - SHELLTAP : un obus ennemi dont la trajectoire par rapport au vaisseau (sa vitesse
    comprise) passe à moins de rayon + 100 u dans les 0,5 s : boost de 0,3 s (ignore l'attente
    du boost normal, mêmes températures que le boost de tir : 260 / 320), cap en travers de
    l'obus du côté où le vaisseau passe (sa glissade), pleine puissance. Au plus un coup toutes
    les 0,3 s après le précédent. Jamais vers un bord / le sol, ni avec un missile verrouillé
    à moins de 3 s (MBEAM), ni moteur bloqué.
  - Log (debug_log) : SHELLTAP (obus dans .. s, écart prévu, vitesse en travers, côté) et
    SHELLTAP end (vitesse en travers avant -> après) ; tag SHELLTAP dans COURSE.
1.33.0 (17/12) - Roquettes RSZO vues et esquivées
  - Correction du log 17/12 18:05 : « E3 a lancé des roquettes, A2 avait LARGEMENT le temps
    de réagir ». Le mod n'en voyait aucune : les lance-roquettes RSZO 220 tirent à 150 u/s
    (table des munitions du jeu) et la liste des obus ne gardait que les corps à plus de
    150 u/s (MIN_SHELL_SPEED, pour ignorer les obus qui retombent). Aucune ligne STRACK de
    16 à 19,8 s. Les roquettes d'un autre RSZO (combat suivant, t 54-57) n'apparaissaient
    qu'une fois accélérées (170 -> 700 u/s), trop tard.
  - foes.rs repère les ennemis armés de RSZO (OID MDL_RSZO*, ligne CALIBRE : « rocket
    launchers n of m »).
  - Un projectile (drapeau obus) tiré par un de ces ennemis compte comme roquette dès 40 u/s.
    Il entre dans la liste des obus (STRACK, esquive, SHELLTAP).
  - Esquive des obus (règle 4) : une roquette est prise jusqu'à 4 s avant son passage (obus :
    shell_dodge_horizon 2,5 s), avec la vitesse du vaisseau retirée de la sienne (une roquette
    lente rencontre le vaisseau là où il sera).
  - ANTI ne prévoit plus les tirs d'un ennemi qui n'a que des RSZO : sa roquette se voit et
    s'esquive une fois partie.
  - Log (debug_log) : ROCKET (lanceur, position, vitesse), une fois par roquette.
1.33.1 (17/12) - Coup de boost contre les roquettes pendant MBEAM, trace du cap
  - Correction du log 17/12 18:05 (combat 2, A1 vers 57 s) : « A1 aurait pu éviter ce
    missile ». Missile vu dès 53,1 s, venant d'en bas à gauche. À 55,66 s le cap d'A1 part à
    gauche, vers le missile, contre sa poussée d'esquive (vitesse 155 -> 116 u/s), règle non
    identifiée. MBEAM le remet à droite à 56,10 s, mais une salve de 6 roquettes de l'ennemi
    0x521561a0 (RSZO) arrive sur sa route : SHELLTAP était coupé sous un missile. Une roquette
    touche à 56,96 s (moteurs 185 -> 1816°, bloqués), puis le missile à 58,98 s (97 -> 81 %).
  - Pendant MBEAM, un obus ou une roquette sur le point de traverser le vaisseau (règle
    SHELLTAP) donne un coup de boost de 0,3 s le long du cap de MBEAM, seulement si ce cap
    emmène le vaisseau du bon côté de la ligne (cosinus >= 0,3). Jamais de demi-tour : MBEAM
    garde le cap.
  - Log (debug_log) : SHELLTAP .. | beam ; CTRACE quand le cap final tourne de plus de 107°
    d'un tick à l'autre : le cap après chaque étape (poussées, beam30, stock, somme, virage,
    strike, isolated, shelltap, mbeam, gardes, sol, sprint) pour trouver la règle qui l'a
    retourné.
1.34.0 (17/12) - MBEAM tient la ligne
  - Remarque sur le log 17/12 18:37 (un combat) : « A2 aurait pu esquiver le 2e missile ».
    Salve de 2 missiles venant de la gauche. Le 1er passe à 130 u (48,8 s), A2 montant à
    152 u/s. Ensuite MBEAM, toujours à angle droit de la ligne missile -> vaisseau, fait
    tourner le cap avec le 2e missile : de -0,30 -0,95 à -0,93 -0,36 (vers la gauche, côté
    missile) en 1 s. A2 freine de 152 à 50 u/s et le 2e missile le touche à 49,86 s
    (100 -> 74 %). À 49,06 s il traversait encore la ligne du missile à 125 u/s : tout droit,
    il passait.
  - Tenir la ligne : sous MBEAM, un vaisseau qui traverse déjà la ligne du missile à 100 u/s
    ou plus, du côté choisi, garde le cap de sa vitesse, pleine puissance, sans le penchant
    de la dernière seconde vers le missile. Pas si ce cap mène vers un bord, le sol, un
    ennemi proche, un canon proche ou à moins de 30° du missile. Sinon MBEAM comme avant.
  - Log (debug_log) : MBEAM hold (missile dans .. s, vitesse en travers, cap) et MBEAM hold
    end (durée, vitesse en travers début -> fin).
1.35.0 (17/12) - SALVO : un seul boost en travers d'une salve groupée
  - Correction du log 17/12 18:37 (combat 1 +76,8 s, A1, 3 missiles à 100-250 u les uns des
    autres) : « booster dans la direction que j'ai choisi. 3 missiles certes, mais ils sont
    proches, il aurait esquivé les 3 en même temps. Pour être encore plus sûr, quelques
    flares ». A1 avait gardé sa glissade (MBEAM « too late to turn », puis MDASH) vers le bas
    à gauche, dans la bande de hauteur des missiles ; touché à 79 s (100 -> 69 %). Il était
    pourtant déjà environ 140 u au-dessus de leur ligne moyenne : ton cap montait.
  - SALVO : au moins 2 missiles verrouillés dans les 3 s, à moins de 350 u du premier et à
    moins de 30° de sa direction, le premier à moins de 2 s : cap à angle droit de leur
    direction moyenne, du côté de leur ligne moyenne où le vaisseau se trouve déjà (à moins
    de 30 u : sa glissade). Jamais vers un bord, le sol ou un ennemi à moins de 600 u (autre
    côté alors). Un boost d'1 s, même à contresens (départ jusqu'à 300°, coupé à 320° comme le
    boost de tir), pleine puissance, 3 leurres (jamais à moins de 1,5 s du missile, comme
    avant). Le cap est gardé jusqu'au passage du dernier missile du groupe.
  - Log (debug_log) : SALVO (missiles, premier dans .. s, cap, raison own side / slide /
    blocked, écart à leur ligne, vitesse en travers, boost, leurres) ; tag SALVO dans COURSE.
1.35.1 (17/12) - MBEAM : côté par la place, courbe jamais vers le missile
  - Correction du log 17/12 19:00 (combat 1 +11,0 s, A1) : « missile verouillé très proche,
    danger soudain, partir en travers en larguant des flares ». Missile tiré d'en bas à
    700 u. MBEAM a pris la gauche (« slide » à -3 u/s : au hasard), vers le mur (x -1139),
    puis la courbe de la 1.31.1 a penché le cap vers la vitesse d'A1, vers le bas, à 61° du
    missile. Touché à 12,78 s (100 -> 90 %). Ton cap : l'autre côté, à droite et vers le haut.
  - Nouveau choix de côté sous 40 u/s de glissade en travers : le côté qui a le plus de
    place (150 u d'écart au moins), sinon celui qui s'éloigne du missile en hauteur (raisons
    « more room », « away from its height » dans la ligne MBEAM).
  - La courbe de la 1.31.1 ne rapproche plus jamais du missile (au plus 12°) ; sinon le cap
    reste à angle droit.
  - CTRACE : l'étape mbeam est notée avant SALVO (elle était comptée dans « salvo »).
1.35.2 (18/12) - missile non verrouillé : rester de son côté de la trajectoire
  - Log 18/12 17:04 : A2 détruit vers 8,2 s à 100 % par un missile verrouillé sur toi. Il
    était à 75 u d'un côté de sa trajectoire ; comme il montait, le côté « où il sera à
    l'impact » (1.21.3) tombait sur la trajectoire, le choix par la place a pris l'autre côté,
    et il a traversé juste devant le missile (91 -> 171 u/s).
  - Missile verrouillé sur un autre vaisseau ou qui a lâché sa cible (il vole droit) : esquive
    du côté où l'allié est maintenant. Il ne traverse que s'il sera déjà de l'autre côté à
    l'impact avec la marge (moitié de sa taille + 150 u). Pile dessus (< 10 u) : sa glissade.
    Ce côté n'est plus retourné par les autres gardes (sol / plafond : il perd seulement sa
    part verticale ; mur, ennemis, sortie d'encerclement : ignorés).
  - Missiles verrouillés sur l'allié : inchangé.
  - Log (debug_log) : STRAY (missile, dans .. s, écart à la trajectoire maintenant et à
    l'impact, raison own side / crossed clear / slide / room).
1.35.3 (18/12) - missiles alliés : esquivés, et pas de tir avec un ami sur la ligne
  - Log 18/12 17:14 (combat 2, 105,9 s) : A1 perd 18 % sans missile ennemi près de lui ; A2
    avait tiré 3 s plus tôt sur un ennemi à 1200 u, et A1 était à environ 120 u de cette
    ligne. Le mod ignorait les missiles alliés.
  - Esquive : un missile allié qui file vers un vaisseau ennemi et dont la trajectoire droite
    passe sur l'allié dans les 2 s est esquivé comme un missile non verrouillé (côté actuel,
    1.35.2). Le tireur ignore son propre missile 0,5 s (à moins de 300 u). Les
    intercepteurs (Sprint) ne comptent pas.
  - Tir : un allié ne lance pas de missile tant que toi ou un autre allié êtes à moins de
    200 u (+ la moitié de sa taille) de la ligne entre lui et sa cible. Toujours actif, même
    sans les règles blindage / vitesse.
  - Log (debug_log) : MSAVE .. in the line: missile held (au plus toutes les 3 s), et
    « | allied missile » au bout de la ligne STRAY.

1.36.0 (18/12)
  - Bouton Standard : nouvelle icône (écusson), même style que le réticule d'Artillerie.
    Fichier Modloader\config\elite_pilots_standard.png, nouveau réglage
    sprite_standard_file. Fichier absent ou qui ne se charge pas : le bouton garde
    sprite_standard (order_unset).

1.37.0 (18/12) - Tir clic par clic, chargeur vidé seulement à coup sûr
  - Demande : à courte/moyenne portée, tirer coup par coup (« clic gauche par clic gauche »)
    pour ajuster la visée, et ne vider le chargeur que s'il sait qu'il va toucher.
  - Log 18/12 17:55 : les obus d'une rafale partaient avant le résultat du premier
    (correction encore à 0) ; 34 DUMP déclenchés par un seul obus au but.
  - Jusqu'à dump_on_hit_range (1000 u), hors DUMP : chaque salve AK-100 / D-80 = un obus par
    canon, la suivante 0,5 s plus tard (±20 %, ou au rechargement si c'est plus long). AIMFIX
    corrige la visée entre deux clics. Au-delà, les rafales courtes comme avant.
  - DUMP : seulement si les 2 derniers obus sur la cible ont touché ou sont passés à moins de
    30 u (le dernier il y a moins de 1,5 s), et si la cible vole comme alors (cap à moins de
    30°, vitesse à moins de 40 u/s). Avant : un seul obus au but dans la dernière seconde.
  - DUMP s'arrête aussi si un obus rate de plus de 60 u (« miss ») ou si la cible change de
    trajectoire (« target turned ») ; retour au clic par clic.
  - Log : « AK-100 click: first click by click volley », « | click » et « clicks N » dans la
    ligne AK-100 fire control, DUMP start .. sure, DUMP end .. (miss / target turned).

1.38.0 (19/12) - lib.rs découpé par fonctionnalité (aucun changement de comportement)
  - lib.rs (7100 lignes) ne garde que les accroches et l'initialisation.
  - Nouveaux fichiers : config.rs (réglages), game.rs (mémoire du jeu), projectiles.rs
    (missiles, obus), enemy_guns.rs (canons ennemis), arena.rs (place dans l'arène).
  - Le pilotage (artillery_steer) est dans steer/ : une fonction par règle numérotée,
    appelées dans le même ordre qu'avant, rangées en placement.rs, missile_dodge.rs,
    shell_dodge.rs, edges.rs, motion.rs et logs.rs.
  - Le code des règles est recopié tel quel ; les constantes sont rangées à côté de
    ce qui les utilise.

1.38.1 (19/12) - Profils rangés dans profiles/ (aucun changement de comportement)
  - Une fiche par profil : profiles/standard.rs et profiles/artillery.rs. Chaque fiche dit
    ce qui distingue le profil : distance de combat, mise à distance, esquives, fuite, icône.
  - Les règles de pilotage sont communes et lisent la fiche au lieu de tester « Artillerie ».
  - Le bouton d'avant-combat passe au profil suivant de la liste : un nouveau profil
    (Assassin plus tard) = un nouveau fichier et sa fiche.
  - elite_pilots.json ne change pas.

1.38.2 (19/12) - L'Artillerie tient vraiment sa distance
  - Constat : logs du 15 au 18/12, distance médiane à l'ennemi le plus proche 930 u en
    Artillerie contre 815 u en Standard. Les règles d'approche (STRIKE, UNDER/OVER,
    ISOLATED) ramenaient l'Artillerie au contact comme un Standard.
  - Artillerie : plus de STRIKE, d'UNDER/OVER ni d'approche ISOLATED (ligne STRIKEWHY :
    « profile »).
  - Nouvelle poussée RANGE (Artillerie, hors repli) : plus près de l'ennemi le plus proche
    que sa distance (0,8 x portée x prudence, max 2500), elle recule ; pleine force (4)
    300 u en dedans. Plus loin, ENGAGE et l'IA du jeu la ramènent. Visible dans « top ».
  - Standard ne change pas ; les esquives restent les mêmes pour les deux.

1.38.3 (19/12) - Artillerie : traversée vers le côté vide (FARSIDE)
  - Demande (log 21:43, A2 à +69 s) : « c'est un artilleur. Les ennemis sont regroupés sur
    un côté de l'arène, il doit alors aller de l'autre côté ». Il restait coincé entre
    les ennemis et le mur droit.
  - Artillerie : tous les ennemis à au moins 200 u dans une moitié de l'arène, l'allié dans
    la même moitié, aucun obus en approche ni missile verrouillé sur lui : il traverse vers
    le meilleur point de l'autre moitié (le plus loin des ennemis). Tout droit si le chemin
    est libre, sinon par un point au-dessus du groupe ; abandon si le chemin se bloque,
    au bout de 12 s ou une fois arrivé.
  - Les esquives restent prioritaires ; Standard ne change pas.
  - Log : FARSIDE 0x.. at x .. y .., enemies on x +/-: crossing to .. .. (over the group).

1.38.4 (19/12) - Recharge des IA : celle de hf_ai par défaut
  - ai_reload_stock passe à false par défaut : les vitesses de recharge de hf_ai.json
    (reload_rate_ally / reload_rate_ai) s'appliquent aux IA alliées et ennemies.
    true remet la vitesse du jeu (1.0).

1.38.5 (19/12) - Artillerie : garde son côté (SIDE)
  - Demande (log 22:07, A2 à 22:08:20) : « il aurait dû rester sur le côté gauche. Il n'est
    pas censé se retrouver à cet emplacement ». Il glissait vers le centre, poussé par
    l'écartement (SPACE) et l'approche (MOVE).
  - Artillerie : tous les ennemis dans une moitié de l'arène, l'allié dans l'autre, aucun obus
    en approche ni missile verrouillé sur lui : il reste à au moins 200 u du centre de son
    côté. Poussée vers son côté dès 300 u avant cette limite (5 à la limite, jusqu'à 7,5
    au-delà), plus forte s'il va vite vers le centre.
  - Les esquives passent avant ; Standard ne change pas. Poussée affichée SIDE dans les logs.

1.38.6 (19/12) - Artillerie : tient sa distance plus tôt
  - Demande (log 22:13) : A1 en Artillerie est passé de 1800 à 630 u de l'ennemi en 10 s
    environ (100 u/s), touché à 100 -> 75 %, puis parti à 66 %. Le cap du jeu l'attirait et
    RANGE arrivait trop tard (2 à 1124 u, 4 seulement à 900 u).
  - Sous sa distance + 400 u, la part du cap du jeu qui va vers l'ennemi le plus proche est
    retirée (il garde sa part de côté).
  - RANGE compte la distance qu'il aura dans 1,5 s à sa vitesse d'approche, et pèse 6 au
    lieu de 4.
  - Les esquives ne changent pas ; Standard ne change pas.

1.38.7 (19/12) - Tir à longue portée (LONGRANGE)
  - Demande : « je souhaite qu'un allié tire, qu'importe sa portée effective », « sauf pour
    le petit calibre ». Log 22:19 : A2 (130 mm, Artillerie) restait à 1600-2100 u sans tirer.
  - Le jeu ne tire que si le point visé est à portée de l'arme du vaisseau (0x14007ba84 /
    0x14007bd55). Pour les alliés, les canons au-dessus de 57 mm passent outre : ils tirent dès
    qu'ils sont alignés, à toute distance.
  - Inchangés : 37 / 57 mm, ennemis, ton vaisseau, le contrôle de tir AK-100 / D-80 (espacement,
    réserve, salves), la retenue avec un ami dans l'axe, la règle du chargeur plein du jeu.
  - Réglage ally_long_range (true).

1.38.8 (19/12) - Les petits canons ne sont plus une cible
  - Demande : « l'allié devrait ignorer les cibles ne possédant que le calibre 37mm ».
  - La règle de la cible la plus proche (target_nearest) saute les ennemis dont tous les canons
    sont du plus petit calibre (37 mm, MDL_CANNON_30_6). L'allié change de cible s'il visait l'un
    d'eux. S'il ne reste que ceux-là, il les attaque.
  - Inchangé : il esquive leurs obus et en tient compte pour se placer ; contrôle de tir, portée,
    canons de 180 mm.
  - Réglage ally_ignore_light (true). Ligne TARGET : « light-only enemies skipped ».

1.38.9 (20/12) - Missile perdu : l'allié continue sur sa lancée
  - Log 12:17 : A2 a été détruit par un missile verrouillé sur toi. Il était à 39 u de sa
    trajectoire et glissait vers l'autre côté à 144 u/s (69 u de l'autre côté à l'impact).
    Gardé de son côté (1.35.2), il a freiné jusqu'à 17 u/s et a fini sur la trajectoire.
  - Contre un missile qui ne le vise pas, l'allié prend le côté où il sera à l'impact, son élan
    compris, dès que ce point est à 30 u ou plus de l'autre côté. Sinon, règle de la 1.35.2.
  - Ligne STRAY : « carried across ».

1.38.10 (20/12) - Esquives avec plus de marge
  - Demande : « arrêter que les alliés cherchent à esquiver de justesse les projectiles ».
  - Anticipation (ANTI) : l'allié vise 80 u au-delà de son bord et du cône de la salve (10 avant).
    Le boost est demandé dès que la poussée seule n'y suffit pas.
  - Obus en vol : shell_dodge_margin passe à 150 (80 avant), aussi dans ta config.
  - Missile qui ne le vise pas (STRAY) : rayon entier + 200 u (moitié du rayon + 150 avant).
  - Contrepartie : plus d'obus pris en compte, donc plus de mouvement et de chauffe.

1.38.11 (20/12) - Missile en approche : pas de demi-tour
  - Corrections du log 12:31 : « C'est trop tard pour changer d'avis! », « il aurait du poursuivre
    sur sa glissade. Faire demi tour pour esquiver une autre salve d'obus est très risqué ».
  - SALVO : si la glissade met l'allié à 30 u ou plus de l'autre côté de l'axe des missiles quand
    le premier arrive, il continue de ce côté (« carried across »), au lieu de revenir du sien.
  - MBEAM : un demi-tour contre la glissade n'est pris que s'il finit 1 s avant le missile, avec
    un freinage de 80 u/s par seconde (0,5 s et 110 avant). Sinon « too late to turn ».
  - ANTI : avec un missile verrouillé sur lui à moins de 4 s, l'allié ne fait plus demi-tour
    contre une salve d'obus ; il continue sa glissade en accélérant (« held missile slide »).

1.38.12 (20/12) - Coup sec contre un missile (MJINK)
  - Log 12:51, combat 5 : A1 a glissé devant un missile verrouillé sur lui. « il aurait juste
    fallu qu'il fasse un net petit coup vers le haut ». Rien ne l'écartait de la ligne au dernier moment.
  - Entre 1,5 s et 0,6 s avant le missile, si la glissade le ferait passer devant (à moins de son
    rayon + 150 u de la ligne à l'impact), l'allié donne un net coup perpendiculaire à la ligne,
    du côté où il est, à pleine poussée avec boost, tenu jusqu'au passage du missile (+0,3 s).
  - Passe devant OPEN, DODGE, ANTI et le maintien MBEAM ; pas si ce côté est bloqué (sol, plafond,
    mur) ni pendant une salve (SALVO). Ligne MJINK dans le log.

1.38.13 (20/12) - MJINK aussi pendant les salves
  - Correction du log 13:15 (A2, 2 missiles qui se suivent) : « descendre doucement, et ensuite faire
    le fameux coup de boost net [...] Coup net un peu plus long vu que 2 missiles se suivent ».
  - MJINK fonctionne aussi pendant une salve (SALVO) et passe devant son cap.
  - Les missiles verrouillés qui arrivent moins d'1 s après le premier sont couverts par le même
    coup, tenu jusqu'au passage du dernier (+0,3 s, 2,5 s au plus), boost sur la même durée.

1.38.14 (20/12) - Traversée d'un missile à pleine poussée, sans boost
  - Comme le joueur : quand l'allié traverse la trajectoire d'un missile verrouillé sur lui, il
    sprinte (moteurs à fond, vitesse voulue 320 u/s) au lieu de rester presque au ralenti.
  - Ce sprint n'est plus coupé parce que le cap pointe vers le groupe ennemi (A1, log 12:51 :
    6 refus « foes », 170 u/s à 0,08 de poussée). Il l'est encore avec un ennemi juste devant
    (450 u), le sol, le plafond, un mur ou des moteurs trop chauds. Aucun boost ajouté : le boost
    reste réservé aux esquives. Ligne XSPRINT dans le log.

1.38.15 (20/12) - MJINK seulement en approche lente
  - Log 13:43 : en approche lente (moins de 100 u/s vers la ligne), le coup net marche (1 touché
    sur 9). Plus vite, il retournait la glissade et l'allié s'arrêtait presque devant le missile
    (150 -> 5 u/s), touché deux fois.
  - MJINK seulement si l'allié approche de la ligne à moins de 100 u/s, et jamais si sa glissade
    le fait déjà finir à plus de son rayon + 100 u de l'autre côté. Une traversée rapide continue
    (sprint XSPRINT, sans boost).

1.38.16 (20/12) - MJINK en approche plus lente encore
  - Série de test 14:18 : entre 80 et 100 u/s vers la ligne du missile, l'allié mettait environ 1 s
    à inverser sa vitesse et se retrouvait presque arrêté à l'impact (143 -> 31, 87 -> 1 u/s), touché.
  - MJINK seulement si l'allié approche de la ligne à moins de 60 u/s (100 avant). Au-dessus, il
    continue sa traversée (sprint, sans boost).

1.38.17 (20/12) - Log du joueur coupé par défaut
  - player_log passe à false par défaut (code et elite_pilots.json) : les lignes PLAYER et COURSE ne
    servent qu'aux analyses et faisaient grossir le log. debug_log était déjà à false.

1.38.18 (20/12) - Chevron sous les alliés au lieu de l'étoile
  - Demande : un repère plus discret que l'étoile cyan au-dessus des alliés. L'étoile est le sprite
    sign_friend du jeu, recoloré par hf_ally (sa couleur, à 0x14029e009, n'est pas touchée).
  - L'appel qui la dessine (0x14029e044) dessine à la place un petit chevron fin, cyan éteint à
    70 %, 22 px sous le centre du vaisseau. Mêmes cas que l'étoile : vaisseau ami, pas en zoom lointain.
  - Réglage ally_chevron (true). false = l'étoile revient. Ligne CHEVRON au démarrage.

1.38.19 (21/12) - Chevron plus épais
  - Demande : « le chevron devrait être un peu plus épais ». Trait de 2,5 px (1,6 avant), à
    l'échelle du sprite.

1.38.20 (24/12) - Standard tient ses distances face au 180 mm
  - Demande : une vraie distance de sécurité contre les gros calibres, 180 mm seulement (pas le 130).
    Avant, la poussée CLOSE ne valait qu'environ 1,5 sur 6 à 600 u, et STRIKE l'ignorait.
  - STRIKE : jamais sur un ennemi équipé de 180 mm, ni sur un ennemi à moins de 800 u de lui
    (raison "heavy" dans STRIKEWHY).
  - HEAVYHOLD : poussée jusqu'à 6 dès 800 u, pleine à 500 u, calculée 1,5 s à l'avance pour freiner
    avant. La route du jeu perd peu à peu sa part vers cet ennemi entre 1200 et 800 u. ISOLATED est
    coupé pendant ce temps. Un allié à courte portée tient 85 % de sa portée, pour pouvoir tirer.
  - Artillerie inchangée. Pendant un repli, rien ne change. Tag HEAVYHOLD.

1.38.21 (24/12) - Le 180 mm tire même sans gros vaisseau
  - Demande : le 180 mm vise les gros vaisseaux, mais ne doit pas se retenir quand il n'y en a pas.
    Avant, « gros » se mesurait seulement par rapport au plus gros ennemi : log du 22/12 20:58, cible
    de 90 pièces retenue parce que le plus gros en avait 158.
  - La retenue ne joue que si un ennemi en vie a au moins 180 pièces (big_gun_big_parts). Logs du
    12 au 24/12 : petits de 40 à 179 pièces, gros de 200 à 358, rien entre les deux.
  - Ligne BIGGUN : "fire (no big enemy)" dans ce cas.

1.38.22 (24/12) - Un allié avec du 180 mm vise le plus gros ennemi
  - Demande : « si le vaisseau a le gros calibre, qu'il concentre ses tirs seulement sur la cible la
    plus grosse ». Remplace BIGGUN (1.16.0 et 1.38.21), qui retenait le tir : le 180 mm n'est plus
    jamais retenu à cause de la taille de la cible.
  - Cible = l'ennemi qui a le plus de pièces ; elle ne change que si un autre a au moins 15 % de
    pièces en plus. Les autres canons du vaisseau suivent (une seule cible par vaisseau).
  - Exception : un ennemi à moins de 450 u, il vise le plus proche, puis revient au plus gros quand
    plus aucun n'est à moins de 550 u. Sans 180 mm en état : le plus proche, comme les autres.
  - Réglages big_gun_min_share et big_gun_big_parts retirés. Lignes TARGET "180 mm guns, biggest" /
    "180 mm guns, near".

1.38.23 (24/12) - Plus de lignes de visée sur les alliés
  - Demande : « enlève les lignes de visée pour l'allié ». Le jeu trace une ligne depuis chaque canon
    IA sur le point de tirer, dans les deux camps ; elle n'est plus dessinée pour les vaisseaux amis.
  - Celles des ennemis et leur alarme restent (enemy_laser_warning de QoL à false couperait les deux camps).
  - Réglage ally_aim_lines (false). Ligne AIMLINES au démarrage.

1.38.24 (25/12) - Les IA encaissent comme le joueur
  - Demande : « il faut que tous les IA (allié et ennemi) aient la même durabilité que le joueur ».
  - Le jeu ménage ton vaisseau à deux endroits : dégâts reçus x 0,6 et chaleur laissée par les
    explosions x 0,5 (incendies, moteurs bloqués). Les deux valent maintenant pour tous les vaisseaux.
  - Les conditions de difficulté du jeu restent : là où tu n'as pas ce bonus, les IA non plus.
  - Réglage ai_player_durability (true). Ligne DURABILITY au démarrage. Les taux d'échec et de pièces
    perdues ne se comparent plus à ceux des versions d'avant.

1.38.25 (26/12) - Les bombardiers légers visent le blindage, larguent et partent
  - Demande : « s'il possède des bombes et pas plus que le calibre 37 mm, qu'une fois les bombes
    larguées, ils battent en retraite » et « qu'il focus la cible ayant le plus d'armure, sinon le
    plus gros ».
  - Cible : hf_ally ne largue que sur un ennemi posé, donc ceux-là d'abord ; à défaut ceux en vol.
    Une cible posée est gardée jusqu'à sa destruction ou son décollage.
  - Départ : plus aucune bombe (larguée ou détruite), une fois la remontée de hf_ally terminée.
  - Réglage light_bombers (true). Lignes BOMBERS au démarrage, TARGET "light bomber" et LEAVING.

1.38.26 (26/12) - Plus de demi-tour après un écart brusque
  - Correction du log de 17:41 (combat 16 à +32,2 s) : « Pourquoi fait il demi tour à ce moment ? »
    L'écart brusque (MJINK) envoyait l'allié vers le bas ; il s'arrêtait avant l'arrivée du missile,
    et l'esquive de base (MBEAM) reprenait son ancien côté, vers le haut. Allié détruit.
  - L'esquive de base garde maintenant le côté de l'écart tant que le même missile arrive, droit en
    travers. Le bord de l'arène et le sol restent prioritaires. Ligne MJINK end.

1.38.27 (26/12) - Le second allié arrive plus vite
  - Demande : le délai entre deux alliés est beaucoup trop long. hf_ally attend 3 s, sans réglage ;
    c'est maintenant 0,5 s. Le délai avant le premier reste ally_delay_seconds dans ally.json.
  - Une seule valeur de hf_ally est remplacée, en mémoire, après vérification ; son fichier reste
    intact. Si une autre version de hf_ally ne correspond pas, ses 3 s restent.
  - Réglage ally_gap_seconds (0.5). Ligne ALLYGAP quelques secondes après le démarrage.

1.38.28 (26/12) - Le son des turbines ne tourne plus en boucle
  - Demande : « le bruit n'est pas constant, ça fait une boucle périodique bizarre ».
  - Le jeu n'a que 4 voix pour les turbines et 4 pour les moteurs, tous vaisseaux confondus. À partir
    de 5 vaisseaux, il coupe la plus ancienne pour chaque nouvelle demande, et tous redemandent sans fin.
  - Les vaisseaux des joueurs gardent maintenant leur son ; les autres voix vont aux vaisseaux qu'on
    entend le plus. Correction écrite d'abord dans hf_coop, déplacée ici. Pas encore testée en jeu.
  - Réglage engine_sound_fix (true). Lignes ENGINESOUND au démarrage et au premier combat à plus de
    4 vaisseaux.

1.38.29 (26/12) - Pas de demi-tour entre deux missiles, et des flares
  - Correction du log de 19:39 (combat 2 à +10,6 s) : « c'était trop tard pour faire demi-tour,
    fallait continuer avec des flares ». Le 1er missile passait derrière ; pour le 2e, à 1,4 s,
    l'allié a freiné et fait demi-tour (166 à 96 u/s), puis a été touché.
  - À moins de 2 s de l'impact, un allié lancé garde son sens quand il passe au missile suivant.
    Il continue aussi tout droit quand le missile passe derrière lui, assez loin.
  - Un missile parti après une salve de flares a droit à la sienne. Dans la dernière 1,5 s, les
    flares ne partent que si l'allié fuit avec le missile derrière lui.
  - Lignes MBEAM "salvo, too late to turn" et FLAREVOLLEY "late".

1.38.30 (26/12) - Les 37 mm des alliés gardés pour les missiles
  - Demande : les 37 mm gardent leur chargeur quand un missile approche, puis tirent de petites
    rafales dessus une fois proche. Le jeu vidait les 50 obus en 1,5 s, puis 20 s de recharge.
  - Les 37 mm se taisent dès qu'un missile suit l'allié à moins de 2500 u, puis tirent par 8 obus
    à partir de 500 u. Si l'allié n'a que des 37 mm, il vise le missile dès 900 u.
  - Les alliés ne tirent plus sur les missiles qui ne les suivent pas, quel que soit le canon.
  - La correction de visée apprise sur un vaisseau n'est plus appliquée aux missiles.
  - Réglages light_guns_vs_missiles, light_gun_missile_distance, light_gun_missile_burst et
    guns_own_missiles. Lignes MGUN.

1.38.31 (26/12) - Les 37 mm tirent aussi sur les missiles des autres
  - Demande : « on peut accepter que le 37mm tire sur le missile même s'il n'est pas pour lui. À
    condition que l'allié ne soit pas dans la ligne de mire ».
  - Un allié qui n'a que des 37 mm tire ses petites rafales sur tout missile proche ; ceux qui le
    suivent passent en premier. Avec de plus gros canons, non : le jeu les tourne tous ensemble.
  - Les 37 mm ne tirent pas sur un missile si le joueur ou un allié est dans la ligne de tir,
    devant ou derrière le missile. Ligne MGUN "blocked by a friend".

1.38.32 (26/12) - Les 37 mm voient enfin les missiles
  - Remarque : « j'ai pas vu l'allié tirer avec ces 37mm ». La règle des 1.38.30 et 1.38.31 ne
    gardait que les missiles marqués ennemis, or le jeu ne met pas cette marque sur les missiles :
    elle n'en voyait aucun, et empêchait même de tirer sur ceux des autres.
  - Un missile ennemi est maintenant celui qui suit, ou suivait il y a moins de 2 s, un vaisseau ami.

1.38.33 (26/12) - Jeu figé par la règle des 37 mm
  - Le jeu se figeait quand un allié au 37 mm visait un missile qui venait d'exploser : la liste des
    missiles date d'au plus 0,1 s, et le jeu avait déjà effacé celui-là.
  - Un missile n'est maintenant visé que s'il est encore dans la liste du jeu à cet instant.

1.38.34 (26/12) - Tir lointain des 37 mm sur les missiles
  - Demande : « si aucun missile n'est sur lui, qu'il puisse se permettre de tirer sur des missiles
    assez loin avec un plus grand burst ».
  - Un allié qui n'a que des 37 mm et qu'aucun missile ne suit tire sur ceux des autres dès 1200 u,
    par rafales de 20 obus. Il garde 16 obus par canon, et rien ne part si un ami est dans la ligne.
  - Réglages light_gun_far_distance et light_gun_far_burst.

1.38.35 (26/12) - Plonger un peu, puis remonter franchement devant un missile
  - Correction (21:41, combat 3) : « Esquive sans flaire facile, en faisant un petit coup vers le
    haut ». L'allié plongeait vers le sol et la remontée venait trop tard.
  - UPTURN : s'il plonge et que le sol va l'arrêter avant que le missile passe, il remonte tout de
    suite avec un petit boost, moteurs sous 200°, sans flares pour ce missile.
  - DIP : « j'aime en général plonger légèrement en bas pour préparer le coup vers le haut ». Face à
    un missile seul, il descend à environ 95 u/s, puis remonte 2 s avant l'arrivée. Pas de plongée
    près du sol, avec un ennemi dessous, un tir ou un autre missile qui arrive.
  - Mesuré sur 45 logs : plongée puis remontée, touché 8 à 10 % ; toutes esquives, 16 à 19 %.
  - Réglage missile_dip. Lignes DIP et UPTURN dans le log.

1.38.36 (26/12) - 37 mm : tirer aussi sur le missile qui vise le joueur
  - Correction (21:58, combat 1) : « J'aurais voulu qu'il tir avec ces 37mm sur ce missile qui arrive
    vers moi là ». Au loin, chaque canon gardait 16 obus ; en début de combat il n'en avait que 7 à
    16, donc il ne tirait pas.
  - Contre un missile qui suit le joueur ou un allié, il tire dès 8 obus chargés et en garde 2.
  - Contre les autres missiles éloignés, la réserve de 16 obus reste.
  - Log : chaque ligne MGUN dit pourquoi les canons n'ont pas tiré.

1.38.37 (26/12) - 37 mm : les canons bien pointés tirent aussi de près
  - « Il a plusieurs canons qui couvrent tous les angles mort » : c'était juste, la coque n'y était
    pour rien. Le mod mesurait la visée depuis le centre du vaisseau, le jeu depuis chaque canon.
  - De près, un canon bien pointé passait donc pour mal pointé, surtout vers le haut ou le bas.
  - La visée est maintenant mesurée depuis chaque canon, comme dans le jeu.

1.38.38 (26/12) - Rester à l'équerre du missile, avec une traînée de flares
  - Correction (22:29, combat 2) : « le mieux dans cette situation est d'aller dans cette direction
    en laissant une queue de flare pour que le missile soit laché ». En gardant sa ligne, l'allié
    avait glissé peu à peu vers le missile, et il a été détruit.
  - Si sa ligne va vers le missile de plus de 30° et qu'il reste au moins 2 s, il se remet à
    l'équerre, un peu en fuite.
  - Flares : une toutes les 0,25 s à partir de 3 s avant le missile, au lieu d'un paquet. S'il reste
    moins de 2,25 s, le paquet part comme avant.
  - Log : lignes MBEAM square, « tail » sur FLAREVOLLEY, et l'état des 37 mm qui ne tirent pas.

1.38.39 (26/12) - Fuir à l'opposé du missile quand il ne peut pas le couper
  - « J'esquive en travers les missiles quand je peux. Mais si [...] la situation n'est pas favorable je
    préfère partir dans la direction la plus opposée possible en laissant une petite trainée de
    flare ».
  - FLEE : l'allié part à l'opposé des missiles qui le suivent quand les deux côtés sont bloqués,
    quand traverser le mènerait vers un autre missile, ou quand il n'a plus le temps de traverser
    et s'éloigne déjà. Avec la traînée de flares de la 1.38.38.
  - Pas s'il traverse déjà vite, s'il avance vers le missile, ou à moins de 1,2 s.
  - Mesuré sur 45 logs, un seul missile difficile à couper : le joueur est touché 6 % du temps en
    fuyant, 15 % quand il ne fait ni l'un ni l'autre.
  - Réglage missile_flee. Lignes FLEE dans le log.

1.38.40 (26/12) - Pas de missile vers une cible trop en dessous
  - « Ces missiles stockés sont pointés vers le haut, donc s'il lance un missile vers un ennemi qui
    est en dessous de lui, il y a des risques ». Confirmé dans le log de 18:44 : le missile est
    revenu sur l'allié qui l'avait tiré, -24 % et un incendie.
  - L'allié garde son missile tant que sa cible est à plus de 45° vers le bas, et le tire dès que
    l'angle redevient bon.
  - Réglage missile_max_below. Ligne MSAVE « deg below: missile held » dans le log.

1.38.41 (26/12) - Accélérer quand sa ligne croise celle du missile
  - « Le pire c'est qu'il s'est pris un missile qui était laché en ligne droite ». L'allié gardait sa
    ligne et sa vitesse, et les deux trajectoires se croisaient exactement.
  - CROSS : à moins de 1,5 s d'un missile, si les deux lignes passent à moins de 80 u l'une de
    l'autre, il accélère à fond en travers, du côté où il va déjà, avec le boost si ses moteurs le
    permettent. Si ce côté est bloqué (mur, sol, ennemi), il freine à fond.
  - Mesuré sur 45 logs dans ce cas : touché 56 % du temps en gardant sa vitesse, 11 à 12 % en
    accélérant fort, pour le joueur comme pour les alliés.
  - Réglage missile_cross. Lignes CROSS dans le log.

1.38.42 (26/12) - 37 mm sans délai contre les missiles, plus de freinage à tort
  - Le jeu fait attendre 1,5 s aux canons de l'IA entre l'ordre de tir et le premier obus, mais pas à
    ceux du joueur. Les 37 mm des alliés n'attendent plus quand ils tirent sur un missile.
  - CROSS : l'allié ne freine plus pour un ennemi encore loin, seulement si sa route passe à moins de
    200 u de lui. Le mur, le sol et le plafond comptent comme avant.

1.38.43 (26/12) - Les alliés lourds gardent leurs distances
  - Mesuré sur 14 logs : les alliés légers poussent autant que le joueur, mais les lourds ne peuvent
    pas esquiver un obus, même avec le boost. À moins de 600 u du tireur, 33 à 59 % des obus proches
    les touchent ; entre 600 et 800 u, 15 %, comme les légers.
  - Le mod reconnaît un lourd à son accélération réelle, après une dizaine de secondes de combat. Il
    reste alors à 600 u ou plus de chaque ennemi et ne fait plus de passe au contact.
  - Le recul se fait sans boost. Les esquives, la retraite et les alliés légers ne changent pas.
  - Réglage slow_ally_distance (0 = comme avant). Lignes SLOW dans le log.

1.38.44 (27/12) - Compatible avec hf_hee
  - hf_hee 0.13.6 ne se chargeait pas avec Elite Pilots : les deux mods modifiaient le même test de
    portée des canons. Elite Pilots agit maintenant juste avant et laisse ce test intact.
  - Le tir à longue portée des alliés (ally_long_range) ne change pas.

1.38.45 (27/12) - Un seul côté par salve
  - Correction du 27/12 : sous des roquettes, les deux alliés changeaient plusieurs fois de côté,
    perdaient leur vitesse et étaient touchés.
  - L'allié garde maintenant le même côté pendant toute la salve. Il n'en change que pour un mur, le
    sol, le plafond ou un missile.
  - Il réagit dès le départ des roquettes (avant : environ 1,4 s plus tard). Il part en travers de
    leur ligne, à l'opposé de sa glissade s'il en a le temps.
  - Il ne fonce plus sur un ennemi (STRIKE) tant que des obus ou des roquettes vont le toucher.
  - Lignes VOLLEY dans le log.

1.38.46 (27/12) - Délai entre deux alliés
  - Le délai de 0,5 s entre deux alliés (ally_gap_seconds) n'était pas toujours appliqué : selon le
    démarrage du jeu, ils arrivaient à 3 s d'écart. Il devrait maintenant l'être à chaque démarrage.

1.38.47 (27/12) - Missiles entre alliés
  - Dernier combat du 27/12 (11:58) : un allié a été touché par le missile de l'autre allié (-17 % et
    un feu). Il volait très haut et a plongé en travers de la trajectoire.
  - Un allié ne tire plus de missile si toi ou un autre allié êtes à moins de 300 de sa ligne de tir
    (avant : 200), en comptant votre déplacement le temps que le missile arrive.
  - Très haut, un allié ne plonge plus quand un missile qui ne le vise pas va passer sous lui : il
    reste à sa hauteur jusqu'à ce qu'il soit passé (STRAYLVL dans les lignes COURSE).

1.38.48 (27/12) - Munition spéciale seulement sur la bonne cible
  - Des alliés tiraient des obus de proximité sur des cibles lourdes : le type d'obus est tiré au sort
    à leur arrivée, sans tenir compte de la cible.
  - Le tirage au sort reste, et chaque allié n'a toujours qu'une munition spéciale. Mais il ne s'en sert
    que sur la cible qui convient : perforant à partir de 10 plaques de blindage, proximité en dessous.
    Sur les autres cibles, il tire des obus normaux.
  - Réglage special_ammo_armor. Lignes SHELL dans le log.

1.38.49 (27/12) - Compatibilité avec hf_shipworks_extended
  - Avec ce mod, le bouton qui fait passer un allié de Standard à Artillerie pouvait rester sans
    effet : les deux mods modifiaient la même instruction du jeu. Elite Pilots intercepte maintenant
    le clic juste avant, à un endroit que l'autre mod ne touche pas.

1.38.50 (27/12) - Alliés légers loin des gros canons
  - Des alliés légers s'approchaient des ennemis qui ont des canons de 180 mm et beaucoup de 37 mm.
    45 logs : 8 % de dégâts par minute entre 800 et 1000, 3 % entre 1000 et 1300.
  - Un allié Standard sans 180 mm reste à 1000 de ces ennemis quand leurs 180 mm sont chargés ou le
    seront dans moins de 2 s, et à 800 pendant qu'ils rechargent (moins pour les alliés qui n'ont que
    du 37 ou du 57 mm, pour qu'ils puissent tirer).
  - Quand rien ne le menace, il ne va plus vers ces ennemis et ne passe plus près d'eux pour en
    rejoindre un autre.
  - Quand les deux côtés d'une esquive se valent, il prend celui qui l'éloigne d'eux.
  - Bombardiers légers et alliés avec du 180 mm : inchangés.
  - Réglage heavy_loaded_distance (0 = comme avant). Tag HEAVYLOADED dans les lignes COURSE.

1.38.51 (27/12) - Missile qui lâche l'allié : plus de freinage sur sa route
  - Log de 13:19, dernier combat : un missile lâche un allié 2 s avant de passer. L'allié sortait déjà
    de sa route, mais il gardait le côté choisi quand le missile le suivait, à l'opposé. Il a freiné
    de 82 à 35 u/s sur la route du missile : touché, réservoir en feu.
  - Quand le missile le plus proche ne suit plus l'allié, le côté calculé pour un missile qui va tout
    droit remplace l'ancien, seulement s'il va dans le sens de la glissade (jamais de demi-tour).
  - Tant que le missile suit l'allié, rien ne change.

1.38.52 (27/12) - Vaisseaux plus résistants, moins de carburant en combat
  - Demande : « augmenter un peu la résistance aux dégâts pour tout le monde » et réduire la
    consommation de carburant, puisque les combats dureront plus longtemps.
  - En combat, tous les vaisseaux (le tien, alliés, ennemis) prennent 0,8 fois les dégâts : environ
    25 % de coups en plus. Après le blindage : un obus qui perçait perce toujours.
  - En combat, tous les vaisseaux consomment 0,8 fois le carburant.
  - Carte, atterrissages, résistance des missiles, chaleur et incendies : inchangés.
  - Réglages all_damage_taken et combat_fuel_use. Lignes ALLDMG et COMBATFUEL au démarrage.

1.38.53 (27/12) - Les missiles gardent leurs dégâts normaux
  - Demande : « garder les dégâts normaux des missiles, je veux que ceci reste létal ».
  - L'explosion d'un missile n'est plus réduite par all_damage_taken, quel que soit le vaisseau
    touché. Obus, roquettes et bombes : toujours x 0,8.
  - Ligne ALLDMG « first missile hit ... not reduced » dans le log.

1.38.54 (27/12) - Missiles plus dangereux
  - Demande : missiles « trop faibles ».
  - L'explosion d'un missile n'est plus réduite non plus par le x 0,6 qui protège les vaisseaux :
    environ 67 % de dégâts en plus, sur tous les vaisseaux, le tien compris.
  - La chaleur des explosions garde son x 0,5. Obus, roquettes et bombes : inchangés.
  - Réglage missile_full_damage. Ligne MISSILEDMG au démarrage.

1.38.55 (28/12) - Glissade lente contre les lance-roquettes
  - Méthode de Stereosourcil : partir doucement de côté avant le tir, puis accélérer un peu tout du long.
  - Environ 1,25 s avant le tir d'un lance-roquettes qui le vise, l'allié commence à glisser en travers,
    du côté où il va déjà, sans dépasser 80 u/s. Une fois les roquettes parties, il continue du même
    côté en gagnant environ 35 u/s par seconde, sans demi-tour.
  - Pleine poussée et boost seulement si une roquette va toucher dans la seconde.
  - Il change de côté pour un mur, le sol, le plafond, un ennemi trop près ou un missile.
  - Obus et missiles : inchangés, et ils passent avant. Lignes GLIDE dans le log.

1.38.56 (28/12) - Les 180 mm visent d'abord les ennemis à 4 AK-100
  - Demande : ces ennemis sont dangereux pour les vaisseaux légers.
  - Un allié avec un canon de 180 mm en état vise en priorité un ennemi qui a au moins 4 AK-100 en
    état, même si un autre ennemi est plus gros ou plus près. Tous ces alliés visent le même.
  - Il le garde jusqu'à sa destruction, ou jusqu'à ce qu'il lui reste moins de 2 AK-100.
  - Sans ennemi de ce type : comme avant (le plus gros, ou le plus proche à moins de 450 u).
  - Réglage big_guns_ak100_min. Lignes TARGET « 180 mm guns, AK-100 » dans le log.

1.38.57 (30/12) - Les alliés n'utilisent plus le FSS sous le feu
  - Demande : « avant d'utiliser le fss, il faut que l'allié soit sûr de ne pas être sous le feu ».
  - Dans 5 logs, 29 charges sur 35 étaient parties avec des obus ou roquettes en approche. 7 fois,
    le même vaisseau en a dépensé une deuxième dans les 6 s.
  - L'allié attend maintenant que plus rien n'arrive sur lui (obus, roquette, missile) pendant
    1,5 s. Si un canon est sur le point de lui tirer dessus, il attend 4 s de calme.
  - Inchangé : seulement pour un réservoir en feu près d'un module, et jamais la dernière charge.
  - La ligne FSS du log indique combien de temps l'allié a attendu.

1.38.58 (30/12) - Boost à 2,0 par coups courts, comme toi
  - Tes questions : « pourquoi plafonner à 1,6, moi à 2 je prends pas feu », puis « essaie de voir
    précisément ma façon d'utiliser le boost ». Le plafond visait d'anciens boosts à 3,0.
  - 6404 de tes boosts (18 au 30/12) : 0,5 s en général. Contre un missile, vers 1,1 s avant qu'il
    passe. Avant un tir, environ 1 s avant, pendant 0,8 s. Contre un obus, dans la dernière demi-seconde.
  - Les alliés esquivent maintenant à 2,0 : 0,5 s contre un missile à moins de 1,2 s ou un obus en
    approche, 0,65 s avant un tir, 0,3 s pour les petits coups (SHELLTAP). Avant : 1 s à 1,6.
  - Un coup court à 2,0 chauffe moins (environ 140° au lieu de 180°).
  - Inchangé : pas de boost moteurs chauds, coupure vers 300°, pas de boost en glissade (GLIDE). Les
    boosts qui n'esquivent rien d'immédiat restent à 1,6.
  - dodge_boost reste le maximum. La ligne COURSE affiche « boost 2 » pendant ces coups.

1.38.59 (30/12) - Un missile qui va toucher l'allié passe avant les obus, même s'il ne le suit pas
  - Ta correction (log du 30/12, 18:20) : « Même si le missile ne le suivait pas, pourquoi ne l'a-t-il
    pas évité ? » A2 avait choisi le bon côté, mais l'esquive des obus l'envoyait de l'autre.
  - Quand un missile qui ne suit pas l'allié va passer sur lui dans les 2 s, il décide du cap jusqu'à
    son passage, et l'allié garde le même côté.
  - Les obus sont esquivés du côté qui éloigne aussi du missile.
  - Inchangé : un missile qui suit l'allié passe toujours en premier. Les bords, le sol et le plafond
    gardent leurs règles.
  - Ligne STRAYFIRST dans le log, et la même étiquette dans les lignes COURSE.

1.38.60 (30/12) - Les moteurs restent froids pour le boost contre les missiles
  - Une vieille règle (1.6) laissait les moteurs monter à 1,6 pendant toute l'esquive d'un missile,
    jusqu'à 3,5 s avant son arrivée. Tu ne l'aimes pas : elle est supprimée.
  - Log du 30/12, 19:12 : un allié a chauffé de 154 à 262° pour un missile qui ne le suivait pas. Il
    n'avait plus de boost contre les deux qui le suivaient, et il a été détruit.
  - Maintenant : pleine puissance (1,0) de loin, puis le coup court à 2,0 à moins de 1,2 s.
  - Inchangé : les esquives spéciales (plusieurs missiles, passage devant un missile) gardent leur boost
    à 1,6, limité dans le temps.

1.38.61 (30/12) - Un seul côté d'esquive, commun aux règles contre les missiles
  - Log du 30/12, 19:30 : A2 a changé de côté trois fois en moins d'une seconde contre deux missiles.
    Il est passé de 188 à 69 u/s, a été touché, puis détruit.
  - L'hésitation avait déjà été corrigée, mais règle par règle. Elles partagent maintenant le côté
    choisi par l'esquive de base (MBEAM), jusqu'au passage des missiles.
  - SALVO et CROSS prennent ce côté. MJINK, qui part contre l'élan, ne se lance plus s'il l'inverse.
  - L'allié ne change de côté que si le sol, le plafond, un bord ou un ennemi bloque, ou pour un
    nouveau missile qui lui laisse le temps de tourner.
  - Inchangé : le léger plongeon avant le coup vers le haut (DIP, UPTURN), les flares et les boosts.
  - Sur 759 esquives (26 au 30/12) : 7 % de touchés sans changement de côté, 15 % avec un, 19 % avec
    deux ou plus.
  - Dans le log : « one side » dans les lignes SALVO et CROSS.

1.38.62 (30/12) - Poussée limitée à 100 % hors esquive
  - Hors sprint, rien ne limitait la poussée demandée par le pilote automatique : elle montait jusqu'à
    200 % pour un simple déplacement, sans aucune menace.
  - Logs du 30/12 : ces poussées causaient 24 % des montées de température. Dans 66 % des cas, l'allié
    était déjà à 200° ou plus quand une menace arrivait, donc trop chaud pour booster contre un missile.
  - Hors esquive, l'allié reste maintenant à 100 % au plus. Il refroidit en se déplaçant.
  - Inchangé : les boosts et la poussée des esquives (obus et missiles).
  - Exceptions : près du sol, en chute ou en retraite, il garde toute sa poussée.
  - Dans le log : « EASY » dans les étiquettes de COURSE.

1.38.63 (30/12) - Les alliés laissent brûler un ennemi en incendie
  - Un ennemi en incendie (réservoir en feu) n'est plus pris pour cible : l'allié passe à un autre.
  - Vaut pour tous les alliés : cible la plus proche, canons de 180 mm et bombardiers légers.
  - Si l'ennemi éteint son feu, il redevient une cible.
  - S'il ne reste que des ennemis en incendie, l'allié continue à leur tirer dessus.
  - L'allié garde ses distances et esquive leurs tirs comme avant : un ennemi en feu tire encore.
  - Réglage ally_ignore_burning (true). Ligne TARGET : « burning enemies skipped ».

1.38.64 (30/12) - L'esquive d'un missile n'est plus freinée par les vaisseaux voisins
  - Le jeu écarte chaque allié des vaisseaux dont il se rapproche. Cette poussée peut peser 2 à 4 fois
    plus que la direction de l'esquive : l'allié freinait alors juste avant l'impact.
  - Log du 30/12, 21:46 : A2, entre le joueur et A1, est passé de 184 à 117 u/s avant d'être touché.
  - Sur 102 fins de missile (14 logs) : 6 % de touchés sans poussée contraire, 32 % avec.
  - Pendant l'esquive d'un missile, l'allié ignore maintenant cette poussée.
  - Exception : s'il doit passer à moins de 60 u d'un vaisseau dans les 2 s, il s'en écarte comme avant.
  - Le reste du temps, l'anti-collision du jeu est inchangée.
  - Réglage dodge_ignore_neighbours (true). Dans le log : lignes « AVOID ».

1.38.65 (30/12) - Le coup vers le haut n'est plus abandonné quand un tir arrive
  - Log du 30/12, 21:46 : contre le premier missile, A2 avait commencé la petite plongée qui prépare le
    coup vers le haut. Il l'a abandonnée pour un tir ennemi, puis le missile l'a touché.
  - Pourtant, l'esquive de ce tir allait aussi vers le haut.
  - Maintenant, dans ce cas, l'allié part tout de suite vers le haut, avec un boost si ses moteurs sont
    assez froids.
  - Si le tir s'esquive vers le bas ou sur le côté, rien ne change.
  - Logs du 26 au 30/12 : premier missile touché 12 % du temps après une plongée suivie du coup vers le
    haut, 31 % (9 sur 29) quand elle était abandonnée pour un tir à esquiver vers le haut.
  - Dans le log : « up now » dans les lignes DIP.

1.38.66 (30/12) - Sous une rafale, l'allié ne glisse plus à vitesse constante
  - Log du 30/12, 22:18 : A2 plongeait à vitesse constante entre deux rafales du même canon. L'ennemi
    visait donc en dessous de lui, là où il allait arriver. Il aurait dû monter.
  - Logs du 26 au 30/12, obus bien visés : 51 % touchent un allié qui garde sa vitesse, 6 % quand il
    inverse nettement.
  - Maintenant, si l'allié glisse à vitesse constante depuis plus d'une seconde et que le même canon
    tire encore, il inverse une fois, puis garde ce nouveau côté.
  - S'il est encore en train d'accélérer, il continue dans le même sens.
  - Pas d'inversion contre des roquettes, avec un missile proche, ou si l'autre côté est bloqué.
  - Réglage shot_steady_reverse (true). Dans le log : lignes « RECROSS ... steady slide reversed ».

1.38.67 (31/12) - Esquive des obus selon le calibre
  - L'instant de tir est lu canon par canon : l'ennemi n'ouvre le feu qu'avec un chargeur plein, puis
    attend 1,5 s après la détente. Avant, un seul obus chargé suffisait pour croire à un tir.
  - 100, 130, 180 et 230 mm : l'allié glisse en travers, inverse une seule fois 0,5 s avant le premier
    obus (0,25 s si le boost est prêt), puis garde ce sens jusqu'au dernier obus.
  - 37 et 57 mm : il accélère le long de sa glissade, sans que cette règle demande de boost.
  - Obus proximity : il prend d'abord de la vitesse (110 unités/s) et s'écarte du canon s'il est à moins
    de 900 unités, pour passer plus loin des obus.
  - Jamais d'inversion en pleine rafale. Avant une nouvelle rafale, il inverse si sa glissade est
    restée constante. Remplace la règle de la 1.38.66, qui tournait environ 1 s trop tôt.
  - Réglage shot_by_calibre (true), qui remplace shot_steady_reverse. Dans le log : « calibre » à la fin
    des lignes ANTI, et « new burst, steady slide reversed ».

1.38.68 (31/12) - Nettoyage du code de l'esquive des obus
  - Quatre options éteintes sont retirées : shot_same_line_keep, shot_recross, shot_pre_slide et
    shot_locked_reverse. L'ancienne orbite autour du tireur, désactivée depuis la 0.90, aussi.
  - Le pilotage ne change pas.

1.38.69 (31/12) - Demi-tour au bon moment, missile perdu vu plus tôt, approche pour la salve
  - Obus : l'allié ne se retourne avant une rafale que si sa vitesse est stable. S'il accélère déjà, il
    continue ; s'il freine déjà, il continue de freiner. Avant, son demi-tour en pleine accélération le
    ramenait là où l'obus arrivait (50 % des rafales touchaient, contre 25 % en continuant).
  - Missile qui ne vise pas l'allié : sa propre vitesse compte maintenant pour savoir s'il va le croiser,
    et le moment du passage est le vrai. Il freine donc plus tôt et reste de son côté.
  - Approche : chargeurs presque pleins et aucun ennemi sur le point de lui tirer dessus, l'allié va vers
    sa cible, jusqu'à 450 unités, et lâche sa salve. Ensuite il recharge à plus de 700 unités.
  - Sans boost ni sprint. Rien ne change face aux 180 mm, pour les vaisseaux lents et l'Artillerie.
  - Réglage ally_salvo_approach (true). Dans le log : « gaining » et « braking » dans les lignes ANTI,
    lignes PRESS, tags PRESS et REFILL.

1.38.70 (31/12) - Salve gardée pour l'approche, esquive loin des 180 mm, premier missile d'abord
  - Salve : à plus de 700 unités, un AK-100 allié ne tire que lorsque son chargeur est de nouveau plein. Il
    garde ainsi presque tous ses obus pour l'approche, qui commence à 70 % au moins (avant, souvent 25 %).
    Plus près, ou quand il est sûr de toucher, il tire comme avant.
  - Obus : l'esquive d'un tir ne mène plus un allié léger vers un autre ennemi armé de 180 mm.
  - Missiles : un missile qui vise quelqu'un d'autre mais passe sur l'allié en premier est esquivé d'abord,
    même si un autre, verrouillé sur lui, arrive ensuite.
  - Dans le log : « other 180 mm » dans les lignes ANTI, tag STRAYFIRST.

1.38.71 (31/12) - Missiles près des bords
  - Obus : avant une rafale, si un côté de l'esquive finit près d'un bord de l'arène (côtés, plafond ou sol)
    et pas l'autre, l'allié prend l'autre. Près d'un bord, un missile le touchait trois fois plus souvent.
  - Missiles : près d'un bord, l'allié ne freine plus devant un missile qui passera avant qu'il doive
    s'arrêter. Il garde sa vitesse, sans accélérer.
  - Dans le log : « edge ahead » dans les lignes ANTI, lignes HOLDSPEED.

1.38.72 (31/12) - Pas de demi-tour tardif près des bords
  - Missiles : si un demi-tour n'a plus le temps de se finir avant le missile, l'allié garde son sens même
    près d'un bord. S'il manque de place, il longe le bord au lieu de repartir en arrière.
  - Il ne fait demi-tour que s'il n'a vraiment plus de place, ou si le missile est encore loin.
  - Dans le log : lignes EDGEKEEP, « on near the edge » (CROSS), « edge, too late to turn » (SALVO).

1.38.73 (31/12) - Les alliés blindés attirent le feu
  - Un allié avec au moins 4 AK-100 et 10 plaques d'armure s'approche des ennemis qui n'ont que du 37 ou du
    57 mm.
  - Un allié lent avec au moins 20 plaques s'approche des ennemis à 180 mm dont la munition spéciale est le
    proximity fuse. Si c'est du perforant, il garde ses distances.
  - Il vient jusqu'à être le plus proche de l'ennemi d'environ 200 unités, jamais à moins de 450. Les ennemis
    visent presque toujours le vaisseau le plus proche. Sans boost, et il esquive comme avant.
  - Il arrête s'il est en feu, s'il a perdu la moitié de ses plaques, ou si un autre ennemi plus dangereux est
    trop près.
  - Réglage ally_decoy (true). Dans le log : lignes DECOY, tags DECOY et DECOYIN.

1.38.74 (31/12) - Distance face aux 180 mm : seulement s'ils ont du proximity fuse
  - Les alliés gardent leurs distances avec un ennemi à 180 mm seulement si sa munition spéciale est le
    proximity fuse. Un gros obus normal ou perforant s'évite sans rester loin.
  - Face aux autres 180 mm, ils s'approchent, attaquent et esquivent comme contre n'importe quel ennemi.
  - Dans le log : « with proximity shells yes / no » dans les lignes CALIBRE.

1.38.75 (31/12) - Les alliés lents très blindés attirent vraiment le feu
  - Un allié lent avec au moins 20 plaques ne se replie plus à cause des missiles ou des visées quand il
    attire le feu d'un 180 mm à proximity fuse. Il se replie toujours s'il a perdu trop de pièces, et il
    arrête s'il est en feu ou s'il a perdu la moitié de ses plaques.
  - Un autre ennemi dangereux ne l'empêche d'y aller qu'à moins de 500 unités de sa place (avant 700), et ne
    l'arrête qu'à moins de 450.
  - Il se place plus près de l'ennemi que toi, jusqu'à 300 unités (avant 450).
  - Alliés à AK-100 contre les 37 et 57 mm : inchangés. Dans le log : tag BRAVE.

1.38.76 (31/12) - Attirer le feu : l'allié n'abandonne plus quand l'ennemi recharge
  - L'allié arrêtait d'approcher dès que l'ennemi avait vidé ses canons, donc après chaque salve, puis
    reculait ou partait vers un autre ennemi. Il continue maintenant à s'approcher pendant la recharge.

1.38.77 (31/12) - L'allié lourd approche plus vite, sans boost
  - Un allié lent très blindé qui va attirer le feu d'un 180 mm à proximity fuse vise jusqu'à 140 u/s (avant,
    environ 60), moteurs à 100 % au plus.
  - Il ralentit avant d'arriver à sa place. Dès qu'il esquive, rien ne change.

1.38.78 (31/12) - Attirer le feu des 37 et 57 mm : tous les alliés très blindés
  - Un allié avec au moins 20 plaques d'armure s'approche des ennemis qui n'ont que du 37 ou du 57 mm. Il ne
    faut plus d'AK-100 (avant : 4 AK-100 et 10 plaques). Un Paladin Mk2 en a 24.
  - S'il est lent et qu'il y a aussi un 180 mm à proximity fuse, il va vers celui-là d'abord.

1.38.79 (31/12) - Attirer le feu des 37 et 57 mm : à partir de 17 plaques
  - Le seuil passe de 20 à 17 plaques. Face au 180 mm à proximity fuse, il reste à 20 (alliés lents).
  - C'est le nombre de plaques au début du combat qui compte : l'allié n'arrête plus dès qu'il passe sous le
    seuil, seulement quand il en a perdu la moitié.

1.38.80 (31/12) - Attaque des lance-roquettes pendant leur recharge
  - Un lance-roquettes met environ 19 s à recharger. Les alliés restaient à plus de 1000 unités pendant ce
    temps. Maintenant, dès que tous ses lanceurs sont vides, ils foncent dessus, sans boost.
  - Ils se placent à 300 unités sous l'ennemi si son dessous est sans armure (Gladiator MRL), ou au-dessus si
    c'est le dessus. Sinon ils approchent tout droit jusqu'à 450 unités.
  - Ils s'éloignent 4 s avant la salve suivante. Pas pour les alliés lents, ni près d'un 180 mm à proximity
    fuse. Ils esquivent comme avant.
  - L'armure du dessus et du dessous est lue sur plusieurs mesures : une seule se trompait quand l'ennemi
    penchait. Plus de passage au-dessus d'un ennemi dont le dessous est moins blindé que le toit.
  - Réglage ally_rocket_reload_attack (true). Dans le log : lignes REARM, tag REARM.

1.38.81 (31/12) - Se placer face au côté le moins blindé
  - Quand un allié s'approche pour lâcher sa salve, il arrive du côté de sa cible qui a le moins d'armure,
    au lieu d'aller tout droit. Huit côtés sont comparés, et relus toutes les 5 s : une plaque détruite
    ouvre un nouveau côté.
  - Il ne passe jamais devant l'ennemi pour y aller : il choisit parmi les côtés à sa portée, à 450 unités.
  - Pendant la recharge, entre deux places aussi bonnes, il prend celle du côté le moins blindé.
  - Les esquives et les distances ne changent pas. La visée non plus.
  - Réglage ally_weak_side (true). Dans le log : lignes WEAKSIDE, tag WEAKSIDE.

1.38.82 (31/12) - Plus de boosts pour rien
  - Un canon « en rafale » qui ne tire plus depuis 0,8 s ne compte plus. Avant, l'allié pouvait pousser à
    fond plusieurs secondes contre une rafale finie (log 19:59 : 8 s de trop).
  - Si l'ennemi change de cible, l'allié garde son esquive seulement le temps que les derniers obus tirés
    vers lui passent. Si l'ennemi se tourne vers lui en pleine rafale, il esquive tout de suite.
  - Visé par 2 ennemis ou plus, il n'accélère que si l'un d'eux tire dans les 2 s, et jamais vers un 180 mm
    à proximity fuse. Un missile qui arrive compte toujours.
  - Il attaque un ennemi exposé à sa vitesse normale.
  - L'accélération s'arrête en 0,3 s après le danger (avant : 1 s).
  - Dans le log : lignes SILENTGUN (l'état du canon qui s'est arrêté).

1.38.83 (31/12) - Canons bloqués par leur coque, départ plus tôt avant les roquettes
  - Avec hf_qol, un canon ne tire pas à travers la coque de son propre vaisseau. L'allié n'esquive plus un
    canon ennemi bloqué ainsi. Il en tient compte dès qu'il est dégagé, ou à 5 degrés de l'être.
  - Lance-roquettes qui recharge : l'allié repart 7 s avant la salve suivante (avant : 4 s) et n'entre plus
    s'il reste moins de 9 s.
  - Il n'entre pas, ou il repart, quand un autre lance-roquettes à portée va tirer.
  - Dans le log : lignes HULLBLOCK (canon bloqué, ou qui a tiré quand même).

1.38.84 (31/12) - Les alliés s'approchent des 180 mm pendant leur recharge
  - Un 180 mm ne tire qu'avec son chargeur plein, mais les alliés le croyaient prêt dès le premier obus : ils
    repartaient à 1000 u 3 à 4 s après la salve, alors que la suivante vient 11,7 s après.
  - Ils s'éloignent maintenant 4,5 s avant le tir suivant.
  - Pendant la recharge, un allié aux chargeurs pleins avance jusqu'à 600 u d'un 180 mm à proximity fuse pour
    sa salve, puis ressort. Si cet ennemi a aussi des 37 ou 57 mm, il garde la distance d'avant (800 u).
  - Les alliés lents ne sont pas concernés.
  - Dans le log : « its 180 mm guns reload » dans les lignes PRESS.

1.38.85 (01/01) - Flares immédiats quand les moteurs sont bloqués
  - Un allié aux moteurs bloqués par la chaleur ne peut presque plus esquiver, mais le mod comptait encore sur
    l'esquive s'il allait assez vite en travers du missile : aucun flare ne partait.
  - Moteurs bloqués, il lâche maintenant ses flares dès que le missile est à moins de 4 s, sans attendre.
  - Il peut encore en lâcher jusqu'à 1,2 s avant le missile (1,5 s sinon). Pas plus tard : un flare tiré trop
    près attire le missile sur le vaisseau.
  - Moteurs libres : rien ne change.
  - Dans le log : « engines locked » dans les lignes FLAREVOLLEY.

1.38.86 (01/01) - Meilleur rythme des alliés légers face aux 180 mm à proximity fuse
  - Ils repartaient toujours 4,5 s avant le tir, alors qu'ils avançaient encore : ils étaient au plus près juste
    avant la salve, et au plus loin juste après.
  - Le moment du départ est maintenant calculé selon la distance, leur élan et l'avancée de l'ennemi, pour être à
    1000 u environ 1 s avant le tir (départ 3 à 8 s avant).
  - Arrivés à bonne distance, ils glissent en travers au lieu de continuer à s'éloigner.
  - Après la salve, dès qu'ils n'ont plus rien à esquiver, ils reviennent, sans boost.
  - Ils ne se lancent plus vers un autre ennemi si le trajet passe près d'un 180 mm qui va bientôt tirer.
  - Dans le log : lignes HEAVYLEAVE, et HEAVYSLIDE dans les lignes COURSE.

1.38.87 (01/01) - Icônes rangées dans le dossier Media du jeu
  - Les images des boutons sont maintenant dans Media\Elite_Pilots : artillery.png et standard.png (avant :
    Modloader\config).
  - Un ancien fichier de réglages continue de marcher : l'ancien emplacement est lu comme le nouveau.

1.38.88 (01/01) - Nouveau comportement : Bagarreur
  - Troisième choix du bouton au-dessus de la carte du vaisseau (deux épées croisées).
  - Il se colle à l'ennemi le plus proche dont le plus gros canon est d'un calibre inférieur ou égal au sien. Seuls
    les canons encore en état comptent ; les lance-roquettes 220 comptent comme un gros calibre.
  - Il tient environ 250 u (un peu plus entre gros vaisseaux), même pendant qu'il recharge, jusqu'à l'élimination,
    et tourne autour de sa cible vers le côté le moins blindé.
  - Jamais vers une cible à moins de 600 u d'un ennemi au calibre plus gros, ni en passant près de lui. Face à ces
    ennemis, il se comporte comme un Standard.
  - À moins de 600 u de sa cible, il n'esquive plus les 37 et 57 mm. Il esquive toujours les missiles et les obus de
    100 mm et plus. Les petits obus déjà en vol d'un ennemi qui a aussi un gros canon restent esquivés.
  - Boost seulement pour esquiver. Il ne recule plus sous la seule pression, mais toujours s'il est trop abîmé, et
    il lâche sa cible si son réservoir brûle.
  - Réglages sprite_brawler et sprite_brawler_file. Dans le log : lignes BRAWL, tags BRAWL et BRAWLIN.

1.38.89 (01/01) - Bagarreur : ELIMINATION
  - Bagarreur : quand sa cible est à moins de 600 u, que ses canons sont prêts et qu'il a le temps d'arriver avant
    le prochain tir, il contourne la cible vers un côté peu blindé, s'y colle à environ 150 u (plus pour les gros
    vaisseaux) et vide ses chargeurs. Il s'écarte ensuite à sa distance normale. Aucun boost, sauf pour esquiver.
  - Points faibles mieux lus pour tous les alliés : vraie largeur des pièces et nombre de plaques l'une derrière
    l'autre, sans les pieds ni les antennes (dessous du Gladiator, dessus du Nimrod).
  - Roquettes : petits coups de boost de 0,3 s pendant la glissade si elle gagne trop peu de vitesse, moteurs sous
    200°. Le côté est gardé entre deux roquettes de la même salve.
  - Les boosts refusés pendant une glissade ne retardent plus le boost suivant.

1.38.90 (01/01) - Bagarreur bien plus agressif, lanceurs de roquettes vides
  - Log de 15 h 31 : 25 départs d'ELIMINATION, aucune arrivée. Le bagarreur se colle maintenant au point faible dès
    600 u, même chargeurs vides, et y reste jusqu'à la mort de la cible. Une esquive ne fait que l'interrompre.
  - Il ne s'écarte que pour un missile à moins de 3,5 s, une roquette ou un obus de 100 mm et plus.
  - Il finit sa cible même si elle brûle. Un ennemi plus gros ne lui fait lâcher sa cible qu'à moins de 400 u.
  - Sans blindage faible accessible, il frappe du côté où il est. Canons chargés et aucun tir en 4 s : autre côté.
  - Il avance à environ 130 u/s au lieu de 80, sans boost.
  - Lanceur de roquettes vide (log de 20 h 19) : les vaisseaux lents y vont aussi, à environ 130 u/s au lieu de 90,
    et jusqu'à 250 u au lieu de 300 à 450. Ils repartent toujours 7 s avant la salve suivante.

1.38.91 (01/01) - Esquives agressives du Bagarreur
  - Logs : ce sont ses esquives d'obus qui l'éloignaient de sa cible (jusqu'à 1205 u), pas celles de missiles.
  - Obus : quand les deux côtés se valent, il prend celui qui mène à son point d'attaque. Une glissade ou un
    virage déjà lancé décide toujours avant.
  - Au-delà de 300 u, l'esquive se courbe vers la cible (30° au plus, dès 400 u) et reste surtout en travers du tir.
    Il ne recule plus dans l'axe des canons.
  - Dès que les obus sont passés, il retourne vers sa cible, sans finir sa glissade.
  - Missiles : même esquive, du côté de la cible seulement si ce côté est libre. Roquettes : rien ne change.

1.38.92 (01/01) - Missiles : 37 mm ou proximity seulement
  - Un allié ne tire plus sur un missile qu'au 37 mm, ou avec des canons de 100 à 230 mm chargés en proximity.
  - Sans 37 mm ni proximity, ses canons restent sur sa cible. Avec des 37 mm et d'autres canons, les autres se
    taisent tant que la visée est sur le missile, puis reprennent leur salve une fois revenus sur la cible.
  - Un allié équipé en proximity s'en sert contre le missile même si sa cible est lourde, puis revient aux obus
    prévus pour elle.
  - Dépend du réglage guns_own_missiles (déjà actif). Lignes MGUN.

1.38.93 (01/01) - Quatre corrections du log de 20 h 39
  - Un ennemi en feu à moins de 600 u reste une cible si les autres sont au moins deux fois plus loin (sauf pour
    les vaisseaux à 180 mm, qui gardent leur propre choix).
  - Une rafale qui part nettement ailleurs (plus de 120 u à côté) ne fait plus esquiver.
  - TIGHT : quand un missile est sur le point de passer à côté, l'allié vire à l'opposé de sa course pendant 1 s,
    sans boost, pour que le missile le perde.
  - Repli : sans missile, sans ennemi qui le vise ni obus depuis 1 s, un allié intact revient au combat aussitôt
    (avant : 8 s au moins). La glissade ne continue plus pour des roquettes tirées sur quelqu'un d'autre.
  - Lanceur de roquettes à moins de 600 u : 5 s entre deux salves suffisent pour l'attaquer, sortie 3 s avant.
  - Après le tir de son propre missile, l'allié garde le même côté (le cap s'inversait à chaque instant).

1.38.94 (01/01) - Un ennemi en feu avant les navires à 37 mm
  - S'il ne reste que des ennemis en feu et des navires qui n'ont que du 37 mm, l'allié continue sur l'ennemi en
    feu. Aussi pour les vaisseaux à 180 mm, les bagarreurs et les bombardiers (une bombe demande une cible posée).
  - TIGHT : plus de virage serré s'il freine l'allié, ni si un autre missile arrive dans les 3,5 s.

1.38.95 (01/01) - Missile tiré de près
  - Contre un missile vu à moins de 1,5 s, l'allié part à 45° en s'éloignant au lieu de passer droit en travers,
    en gardant le côté de sa glissade (sauf bord, ennemi, canon proche ou autre missile de ce côté).
  - Ses flares sortent dès que ce missile est derrière lui, même s'il le croise vite (avant : aucune dans ce cas).
  - Ligne de log : « CLOSELAUNCH ».

1.38.96 (01/01) - Les alliés légers attirent les roquettes
  - Léger = rapport poussée/poids de l'atelier d'au moins 4 (Stereo : 4,8 ; Stereo Mk2 et Mk3 : 3,6 et 3,4).
  - Un allié léger se place pour être le plus proche d'un lanceur de roquettes, avec 400 u d'avance sur les autres,
    jamais à moins de 650 u. Un seul allié par lanceur, sans boost. Il glisse quand les roquettes partent et attaque
    pendant la recharge comme avant. Pas en feu, en repli, ni près d'un ennemi plus dangereux (700 u)
    ou d'un 180 mm à obus de proximité.
  - Un allié léger n'est plus pris pour un vaisseau lent quand il a peu bougé au début du combat.
  - Réglage ally_decoy (le même que pour les blindés). Ligne DECOY : « light ally, rocket launcher ».

1.38.97 (01/01) - Dégager ses gros canons
  - Le jeu interdit de tirer à travers sa propre coque. Un Sebastopol pile au-dessus de sa cible est resté 20 s
    sans tirer, chargeurs pleins.
  - Quand aucun de ses plus gros canons n'a la voie libre et qu'un est chargé, l'allié glisse de côté, par le plus
    court, jusqu'à en dégager un. Sans boost ; les esquives passent avant. Pas pour les bagarreurs, ni en feu ou en repli.
  - Réglage ally_clear_guns (true). Lignes de log et tag : CLEARGUN.
