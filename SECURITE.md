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

## 2. Mettre l'application sur internet (serveur)

L'application est un logiciel de bureau ; sur un serveur, elle tourne dans un écran virtuel affiché **dans le
navigateur** (noVNC). Trois barrières successives :

1. **HTTPS** automatique (Caddy + Let's Encrypt) et un **premier identifiant/mot de passe** du navigateur ;
2. le **mot de passe de l'écran à distance** (noVNC) ;
3. la **connexion à l'application** avec son compte et ses droits.

Les devis, factures et contrats créés sont téléchargeables à l'adresse `https://votre-domaine/fichiers/`
(derrière la même protection).

### Installation sur le serveur

```sh
cd logiciel_gestion_location          # le dossier du dépôt (avec vos modèles Word dans modeles/)
cp .env.exemple .env          # puis remplir DOMAINE, ACCES_*, VNC_MOT_DE_PASSE
docker run --rm caddy:2 caddy hash-password --plaintext 'mot de passe du navigateur'   # → ACCES_MDP_HASH
mkdir -p donnees documents
docker compose -f docker-compose.web.yml up -d --build
```

Le nom de domaine doit pointer vers le serveur, et les ports 80 et 443 doivent être ouverts. Ouvrez ensuite
`https://votre-domaine` : navigateur → mot de passe noVNC → écran de connexion de l'application.

### À savoir

* **Un seul écran partagé** : si deux personnes se connectent en même temps, elles voient et pilotent le même
  écran. C'est adapté à un usage par une personne à la fois (bureau + télétravail), pas à plusieurs utilisateurs
  simultanés. Pour du vrai multi-utilisateur simultané, il faudrait une version web de l'application.
* Ne publiez jamais le port 6080 directement : passez toujours par Caddy (c'est ce que fait le fichier fourni).
* Sauvegardez régulièrement le dossier `donnees/` (la base) et `documents/`.
* Le fichier `.env` contient des secrets : ne le partagez pas.
