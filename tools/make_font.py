#!/usr/bin/env python3
"""Build NoteSys Sans from Inter (SIL OFL 1.1).

NoteSys Sans is Inter with a fixed set of OpenType alternates made the default, and a new name:

  cv11  single-storey a        friendlier, closer to handwriting
  cv05  lowercase l with tail  tells l from I and 1 at a glance
  ss03  round quotes/commas    softer punctuation
  ss01  open digits            clearer 6, 9, 4
  zero  slashed zero           0 vs O in code and numbers

Two static instances are written (Regular 400, SemiBold 600), because egui uses one instance
per file. Usage: python3 tools/make_font.py   (needs: pip install fonttools)
"""
from fontTools.ttLib import TTFont
from fontTools.varLib import instancer

SRC = "assets/fonts/Inter.ttf"
FEATURES = ["cv11", "cv05", "ss03", "ss01", "zero"]
FAMILY = "NoteSys Sans"
COPYRIGHT = "Copyright 2020 The Inter Project Authors (https://github.com/rsms/inter). NoteSys Sans is a modified version, distributed under the SIL Open Font License 1.1."


def bake_features(font):
    gsub = font["GSUB"].table
    lookups = set()
    for fr in gsub.FeatureList.FeatureRecord:
        if fr.FeatureTag in FEATURES:
            lookups.update(fr.Feature.LookupListIndex)
    mapping = {}
    for i in sorted(lookups):
        lk = gsub.LookupList.Lookup[i]
        for st in lk.SubTable:
            st = getattr(st, "ExtSubTable", st)
            if lk.LookupType in (1, 7) and hasattr(st, "mapping"):
                mapping.update(st.mapping)
    n = 0
    for table in font["cmap"].tables:
        for cp, g in list(table.cmap.items()):
            if g in mapping:
                table.cmap[cp] = mapping[g]
                n += 1
    return n


def rename(font, style, weight):
    ps = FAMILY.replace(" ", "") + "-" + style.replace(" ", "")
    for rec in list(font["name"].names):
        if rec.nameID in (1, 2, 3, 4, 6, 16, 17, 21, 22, 25):
            font["name"].removeNames(nameID=rec.nameID)
    nm = font["name"]
    for pid, eid, lid in ((3, 1, 0x409), (1, 0, 0)):
        nm.setName(FAMILY, 1, pid, eid, lid)
        nm.setName("Regular", 2, pid, eid, lid)
        nm.setName(f"{ps};NoteSys", 3, pid, eid, lid)
        nm.setName(f"{FAMILY} {style}".replace(" Regular", ""), 4, pid, eid, lid)
        nm.setName(ps, 6, pid, eid, lid)
        nm.setName(COPYRIGHT, 0, pid, eid, lid)
    font["OS/2"].usWeightClass = weight


def build(style, wght, out):
    f = TTFont(SRC)
    inst = instancer.instantiateVariableFont(f, {"wght": wght, "opsz": 14}, inplace=False)
    n = bake_features(inst)
    rename(inst, style, wght)
    inst.save(out)
    print(f"{out}: {n} characters now use NoteSys alternates")


if __name__ == "__main__":
    build("Regular", 400, "assets/fonts/NoteSansSys-Regular.ttf".replace("NoteSansSys", "NoteSysSans"))
    build("SemiBold", 600, "assets/fonts/NoteSysSans-SemiBold.ttf")
