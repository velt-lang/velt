cd /home/user/rows; for i in 1 2; do bash inst.sh b17fk /home/user/rows/fk/app100000 VELT_UNITS_GLUE_TRACE=1 VELT_UNITS_SAY=1 VELT_SEMA_TIMINGS=1 > fk/glue$i; done
grep -c "glue checked again" fk/glue1; grep "glue checked again" fk/glue1 | sort | uniq -c | sort -rn | head -40; grep "app: glue\|velt-units" fk/glue1 fk/glue2 | grep -v "checked again" | head
