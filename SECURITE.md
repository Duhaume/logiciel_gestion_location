# Sécurité : comptes et accès par internet

## 1. Comptes de l'application (toujours actifs)

* Au premier lancement, l'application demande de **créer le compte administrateur** (identifiant + mot de passe
  d'au moins 8 caractères avec lettres et chiffres). Ensuite, **rien n'est visible sans connexion**.
* Menu **🔐 Comptes utilisateurs** (administrateurs) : créer des comptes, choisir leur rôle, les désactiver,
  donner un nouveau mot de passe provisoire, voir les dernières connexions.

| Rôle | Peut faire |
|---|---|
| Administrateur | tout, y compris tarifs, paramètres, import, sauvegarde et comptes |
| Gestion | clients, devis, factures, contrats, création en lot, charges |
| Consultation | voir seulement, aucune modification |

* Les droits sont vérifiés par la base de données elle-même à chaque écriture, pas seulement en cachant des boutons.
* Mots de passe **chiffrés** (Argon2id, sel propre à chaque compte) : personne, même avec le fichier de base, ne
  peut les relire.
* **5 essais manqués** en 15 minutes ⇒ compte bloqué 15 minutes. Le message ne dit pas si c'est l'identifiant ou
  le mot de passe qui est faux.
* **Verrouillage automatique** après 30 minutes sans activité (réglable dans Comptes utilisateurs).
* « 🔑 Mon compte » (en bas du menu) : chacun change son mot de passe (l'ancien est demandé).

## 2. Accès depuis un navigateur (Docker)

Dans Docker, l'application tourne dans un écran virtuel affiché **dans le navigateur** (noVNC), en HTTP sur le
port 9080 (voir [DOCKER.md](DOCKER.md)). Trois barrières :

1. un **identifiant et mot de passe du navigateur** (Caddy), qui protège aussi les documents téléchargeables
   sur `/fichiers/` ;
2. le **mot de passe de l'écran à distance** (noVNC, 8 caractères : VNC n'utilise que les 8 premiers) ;
3. la **connexion à l'application** avec son compte et ses droits.

### À savoir

* **HTTP non chiffré** : le trafic peut être lu sur le réseau. Utilisez l'application sur le réseau local ou à
  travers un VPN (WireGuard, OpenVPN…) ; **n'ouvrez pas le port 9080 sur internet**. Pour un accès direct par
  internet, il faudrait passer Caddy en HTTPS (nom de domaine + Let's Encrypt).
* **Un seul écran partagé** : si deux personnes se connectent en même temps, elles voient et pilotent le même
  écran. C'est adapté à un usage par une personne à la fois, pas à plusieurs utilisateurs simultanés.
* Sauvegardez régulièrement le dossier `donnees/` (la base) et `documents/`.
* Ne publiez jamais le port 6080 de l'application : passez toujours par Caddy (c'est ce que fait le fichier fourni).
* Le fichier `.env` contient les mots de passe : ne le partagez pas.
