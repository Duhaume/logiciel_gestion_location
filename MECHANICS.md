# Règles reprises de « Logiciel 24-26.xlsm »

## Décompilation : ce qui a été tenté

* `core_target_open` sur `Logiciel 24-26.xlsm` → type **ZIP (classeur Office)**. `native_functions_list` et
  `native_strings_find` répondent « A ZIP archive is not native machine code » : il n'y a **aucune fonction machine**.
* `core_target_open` + `core_target_triage` sur la partie macros `xl/vbaProject.bin` (ev_79862e85…) → format
  inconnu ; `native_functions_list` → « Unknown file magic ». C'est un conteneur OLE avec du VBA compressé
  (MS-OVBA) : pas de code x86/ARM, donc ni Ghidra ni `native_function_pseudocode` ne peuvent le lire.
* Le VBA a donc été décompressé directement (flux `VBA/dir` + modules, algorithme MS-OVBA) et les formules lues dans
  les feuilles XML. À la place d'adresses de fonction, chaque règle est rattachée ci-dessous à une **position dans le
  fichier d'origine**, relevée avec `native_bytes_find` (preuve vérifiable par son identifiant).

## Positions relevées dans les fichiers d'origine

| Règle | Fichier (dans le .xlsm) | Position | Preuve |
|---|---|---|---|
| Total forfait `SUM(D7:D12)-D13` | xl/worksheets/sheet4.xml (CréaDevis) | 0x368f | ev_475d667d… |
| Surtaxe `C9*100` | sheet4.xml | 0x1fb7 | ev_5582da85… |
| Remise `C13*100` | sheet4.xml | 0x289d | ev_2f27930f… |
| Tapis `IF(C11>0,Tarifs!I2,0)` | sheet4.xml | 0x2481 | ev_d39c01d4… |
| Technicien `LOOKUP(C12,Tarifs!H4:H9,Tarifs!I4:I9)` | sheet4.xml | 0x2695 | ev_84c785de… |
| Numéro `"SMJB"&TEXT(D3,"-0-")&TEXT(B2,"0")&TEXT(B3,"-0")` | sheet4.xml | 0x0afa | ev_cca1c0bf… |
| Acompte `--MID(M2,25,5)/4` (= prix / 4) | xl/worksheets/sheet5.xml (Suivi_Devis) | 0x19b2 | ev_385f1ce2… |
| Macro `Suivi_loc` (recettes par année) | xl/vbaProject.bin | 0x28199 | ev_aa37b6d2… |
| Module5 → macro Word `SavePubliAsPDFconvplusfact` (contrat) | xl/vbaProject.bin | 0x31608 | ev_8445f9ad… |

L'original est un classeur Excel à macros (pas un programme compilé) : il n'y a pas de fonctions machine à décompiler.
Les « adresses » ci-dessous sont donc des **cellules** (formules) et des **procédures VBA** extraites du
`vbaProject.bin` (UserForm2, UserForm3, Module3, Module5). Rien n'a été estimé sans avoir été cherché d'abord.

## Calcul d'un devis (feuille CréaDevis)

| Élément | Règle | Source |
|---|---|---|
| Salle (Studio) | prix lu dans la grille selon le code « nombre de jours » : 1→1200, 2→2200, 3→3000, 4→3600, 5→4100, 6→4500, 7→4900, 8→6100 (exception), 9 (« Soir »)→900 | CréaDevis!D7 = LOOKUP(C7, Tarifs!B2:B12, Tarifs!C2:C12) |
| Foyer | 1→500, 2→900, 3→1300, 4→1800, 5→2000, 7→720, 9 (soirée)→400 | CréaDevis!D8 = LOOKUP(C8, Tarifs!E2:E9, Tarifs!F2:F9) |
| Surtaxe | n × 100 € | CréaDevis!D9 = C9*100 |
| Salle de réunion | 0,5→125, 1→250, 2→500, 3→750, 4→1000, 5→1100, 6→1350, 7→75, 9→25 | CréaDevis!D10 = LOOKUP(C10, Tarifs!P2:P11, Tarifs!Q2:Q11) |
| Tapis de danse | 200 € si coché | CréaDevis!D11 = IF(C11>0, Tarifs!I2, 0) |
| Technicien | 1→240, 2→480, 3→720 | CréaDevis!D12 = LOOKUP(C12, Tarifs!H4:H9, Tarifs!I4:I9) |
| Remise | n × 100 € déduits | CréaDevis!D13 = C13*100 |
| Total forfait | somme des lignes − remise | CréaDevis!D19 = SUM(D7:D12) − D13 |
| Lignes en plus | ex. chambre 4 × 70 € ajoutée au total (modèle 2) | CréaDevis!W68:W70, Tarifs!S2:T2 « 70E/nuit » |
| Extras du catalogue | Piano 600 €, forfait répétition 120 €/h | Tarifs!H3:I3, Tarifs!H9:I9 |
| Acompte | 25 % du total, non remboursable | Suivi_Devis!I = Prix/4 ; CréaDevis!T32, Z34 = X15/4 |
| Reste à payer | total − acompte | Suivi_Devis!AZ = E − I |
| Validité | 3 mois | CréaDevis!T30 « Devis Valide 3 mois » |
| Relance | convention + 30 jours / 1er jour + 30 jours | Suivi_Devis!BA = J+30, BB = T+30 |

Le nouveau logiciel garde ces valeurs dans une table `tarifs` modifiable (écran « Tarifs & motifs »).

## Numérotation

* Devis : `SMJB-{version}-{date du devis en numéro de série Excel}-{n° client}` —
  CréaDevis!B1 = "SMJB" & TEXT(D3,"-0-") & TEXT(B2,"0") & TEXT(B3,"-0"). Une « nouvelle version » remplace le
  bouton *Recall* (UserForm2.CommandButton8) et la case « Numéro devis » (CheckBox10/TextBox24).
* Client : numéro suivant (Dossier_Client commence à 10 ; UserForm2.CommandButton2 = dernière ligne + 9).
* Facture : `AAAA` + séquence sur 6 chiffres, ex. `2024000009` — valeurs de la colonne « Payé » (Suivi_Devis!L,
  feuilles 2023-2025). Le format de la séquence est **déduit** de ces valeurs.

## Textes du devis

* Intitulé (où {lieu} est le « Nom du lieu loué » réglé dans Paramètres) : salle principale → « Location {lieu} »
  (code 9 → « Location Soirée {lieu} »), sinon foyer → « Location Foyer {lieu} », sinon « Location Salle de réunion {lieu} » ; versions allemandes
  « … Vermietung » (CréaDevis!T15/T16, A27:A39).
* Lieu / Platz : {lieu} (+ Salle de réunion), Foyer (+ Salle de réunion), Salle de réunion (Suivi_Devis!AP/AQ,
  CréaDevis!A50:A62).
* Dates : jusqu'à 7 jours + répétitions ; « Entre … et … » quand la case *Entre* est cochée (CréaDevis!J1,
  T21:X24, F38:I41).
* Conditions : validité 3 mois, acompte 25 %, matériel non inclus, nettoyage inclus, pas de TVA (CréaDevis!T30:T43).

## Données (ancienne « Code » encodée → base SQLite propre)

* `Code` (CréaDevis!F19) = date+client - salle - foyer - surtaxe - remise - réunion - entre - tapis - motif - total
  (ancien format sans entre/tapis : 8 champs). Décodé à l'import par découpage, pas par position (MID).
* `Code Dates` (CréaDevis!G19) = numéros de série sur 5 chiffres collés ; 10000 = vide ; 7 jours puis répétitions.
* Les feuilles 2023…2027 = copies de Suivi_Devis filtrées Accepté = 1 et année du 1er jour (macro
  Module3.Suivi_loc) → écran « Recettes par année » calculé à la volée.
* Les tarifs ont changé au fil du temps et le technicien n'était pas enregistré : à l'import, l'écart entre le
  montant du classeur et le barème actuel devient une ligne « Ajustement (barème à la date du devis) », pour que
  les 163 devis gardent leur montant exact (vérifié par le test `import_et_contrat`).

## Contrat (Module5 + modèle Word)

* L'original ouvre `Convention.facture.docx` et lance la macro Word `SavePubliAsPDFconvplusfact` (publipostage).
* Le modèle de convention trouvé utilise les champs de fusion `Nb_Devis`, `Date_Convention`, `Associationent`,
  `Contact`. Le nouveau module remplit ces champs (et d'autres : Prix, Acompte, Dates, Lieu, Motif…, ou des
  repères `{{champ}}`) directement dans une copie du .docx, sans Word ni macro.

## Charges (UserForm3 / DataCharges)

* Date, intitulé, prix, label ; labels par défaut : Ménage, Entretien, Matériel, Salaire, Autre (DataCharges!K2:K6).

## Valeurs estimées

* Codes salle principale 8 (6100 €), Foyer 7 (720 €), Salle de réunion 7 (75 €) et 9 (25 €) : **exceptions** selon la
  personne (« ne pas s'en soucier »). Gardés avec leur prix pour les anciens devis, libellés « Exception ».
* Mise en page de la facture : l'original la produit dans Word (fichier sur un lecteur réseau, absent) ;
  mise en page **estimée**, délai de paiement 30 jours **déduit** de « Convention + 1 mois ».

## Modèles Word du dossier « docs » du projet (ajout)

* `Convention Type à modifier.docx`, `Facture Accompte.doc`, `Modèle factures.doc` sont des modèles de
  **publipostage Word** dont la source était la feuille Suivi_Devis. Leurs champs portent donc les noms des colonnes :
  Devis_N, Client_, Asso, Contact, Adresse_, Code_Postal, Ville_, Pays, Prix, Acompte, Reste_à_payer, Lieu, Platz,
  Motif1, Motif_Allemand, Technique_, Tapis_De_Danse_, Date_J1…Date_J7, Date_Dernier_jour, Répétition_1…3,
  Convention_, Convention__1mois, J1__1Mois, Today, Date_ (relevés dans les fichiers, `instrText MERGEFIELD …`).
* Facture d'origine = « AVIS DES SOMMES A PAYER » : référence = n° de devis, Exécutoire = date de convention,
  échéance = Convention + 1 mois (Suivi_Devis!BA), montant sans « € » dans le champ (le modèle ajoute « € »).
  Les montants sont donc écrits « 1200 » / « 942,50 ».
* Les options de date Word (`\@ "dd/MM/yyyy"`, `\@ "MM/yyyy"`) sont appliquées. Le modèle de facture contient
  « 05/ » tapé avant le champ d'échéance : retiré quand la date complète est écrite.
* Les .doc sont convertis une fois en .docx avec LibreOffice (dossier « Modèles convertis »).
* Le dossier docs ne contient que des modèles, pas l'historique : l'historique vient du classeur (devis depuis
  2023) et d'un dossier d'anciennes conventions / factures parcouru par l'écran Paramètres (numéro SMJB-… dans le
  nom ou le contenu → document relié au devis).
