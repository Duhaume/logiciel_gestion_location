# Modèles Word

Déposez ici vos modèles de publipostage (ils ne sont **pas** envoyés sur GitHub) :

* la convention (nom contenant « convention »), par ex. `Convention Type à modifier.docx`
* la facture d'acompte (nom contenant « facture » et « acompte »), par ex. `Facture Accompte.doc`
* la facture de solde / totale (nom contenant « facture »), par ex. `Modèle factures.doc`

L'application les trouve toute seule. Les champs de fusion reconnus portent les noms des colonnes de l'ancien
classeur : `Devis_N`, `Asso`, `Contact`, `Adresse_`, `Code_Postal`, `Ville_`, `Prix`, `Acompte`, `Reste_à_payer`,
`Date_J1`…`Date_J7`, `Répétition_1`…`3`, `Lieu`, `Platz`, `Motif1`, `Motif_Allemand`, `Convention_`,
`Convention__1mois`, `Today`… (ou des repères `{{Asso}}`). Les anciens `.doc` sont convertis avec LibreOffice.

Avec Docker, ce dossier est monté en lecture seule dans `/docs` (variable `DOSSIER_MODELES` pour en choisir un autre).
