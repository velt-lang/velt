# Replaces the import block from "velt/lang/map/table" in map.velt with the given names.
/^import \{$/ { buf = $0; inblk = 1; next }
inblk == 1 {
  buf = buf "\n" $0
  if ($0 ~ /^\} from "/) {
    inblk = 0
    if ($0 ~ /velt\/lang\/map\/table/) {
      print "import {\n  mapAppend,\n  mapCompact,\n  mapDropEntries,\n  mapRemoveSlot,\n  mapTidy,\n} from \"velt/lang/map/table\";"
    } else {
      print buf
    }
  }
  next
}
{ print }
