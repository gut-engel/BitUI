#!/usr/bin/env bash
# Measure BitUI's memory use against the budget in ARCHITECTURE.md §11.
#
# A single number is misleading for a compositor, so this reports three:
#
#   OWN     anonymous memory, heap, stack and the BitUI binary itself.
#           This is what BitUI's own code costs, and the only figure BitUI
#           fully controls. It is what the per-component budget applies to.
#   GPU     the graphics driver stack (NVIDIA/Mesa/gallium/LLVM, DRM nodes).
#           Hardware-dependent, shared with every other GL process, and
#           largely file-backed clean pages the kernel can evict. BitUI can
#           influence it only by which devices and drivers it initialises.
#   LIBS    other shared libraries (libc, Qt, xkbcommon, ...).
#
#   TOTAL   PSS, the number comparable to "GNOME idles at 800 MB".
#
# All figures are PSS (proportional set size): private pages plus a fair share
# of shared ones. RSS double-counts shared libraries across processes and VSZ
# is meaningless for a process that maps a GPU.
set -uo pipefail

# component:own_budget_mb   (ARCHITECTURE.md §11)
BUDGETS="bitui-compositor:25 bitui-shell:60 bitui-notificationd:8"
OWN_SESSION_CEILING=100

pids_for() {  # match on the executable, since comm is truncated at 15 chars
  local name=$1 p exe
  for p in /proc/[0-9]*; do
    exe=$(readlink "$p/exe" 2>/dev/null) || continue
    [[ "${exe##*/}" == "$name" ]] && echo "${p#/proc/}"
  done
}

# Sum PSS per category for one pid: prints "own gpu libs total" in KB.
categorise() {
  awk -v self="$2" '
    /^[0-9a-f]+-[0-9a-f]+ / {
      name = ($6 == "" ? "[anon]" : $6)
      if (name == "[anon]" || name == "[heap]" || name ~ /^\[stack/ || name == self)
        cat = "own"
      else if (name ~ /nvidia|gallium|libLLVM|mesa|libdrm|libvulkan|libGL|libEGL|libgbm|\/dev\/dri|\/dev\/nvidia/)
        cat = "gpu"
      else
        cat = "libs"
    }
    /^Pss:/ { sum[cat] += $2; total += $2 }
    END { printf "%d %d %d %d\n", sum["own"], sum["gpu"], sum["libs"], total }
  ' "/proc/$1/smaps" 2>/dev/null || echo "0 0 0 0"
}

mb() { awk -v k="$1" 'BEGIN{printf "%.0f", k/1024}'; }

own_total=0; grand_total=0; over=0; found=0

printf '%-22s %7s %7s %7s %7s %7s  %s\n' COMPONENT PID OWN LIMIT GPU LIBS "TOTAL(PSS)"
printf '%s\n' "---------------------------------------------------------------------------"

for entry in $BUDGETS; do
  name=${entry%%:*}; budget=${entry##*:}
  pids=$(pids_for "$name")
  if [[ -z "$pids" ]]; then
    printf '%-22s %7s %7s %7s %7s %7s  %s\n' "$name" - - "$budget" - - "not running"
    continue
  fi
  for pid in $pids; do
    found=1
    exe=$(readlink "/proc/$pid/exe" 2>/dev/null)
    read -r own gpu libs total < <(categorise "$pid" "$exe")
    own_mb=$(mb "$own"); total_mb=$(mb "$total")
    own_total=$(( own_total + own_mb )); grand_total=$(( grand_total + total_mb ))
    if (( own_mb > budget )); then status="OVER BUDGET"; over=1; else status=ok; fi
    printf '%-22s %7s %7s %7s %7s %7s  %s\n' \
      "$name" "$pid" "$own_mb" "$budget" "$(mb "$gpu")" "$(mb "$libs")" "$total_mb  $status"
  done
done

printf '%s\n' "---------------------------------------------------------------------------"
if (( found == 0 )); then
  echo "No BitUI processes running. Start one with scripts/dev-run.sh"
  exit 0
fi

if (( own_total > OWN_SESSION_CEILING )); then
  verdict="OVER BUDGET"; over=1
else
  verdict=ok
fi
printf '%-22s %7s %7s %7s %7s %7s  %s\n' \
  "SESSION" "" "$own_total" "$OWN_SESSION_CEILING" "" "" "$grand_total  $verdict"

printf '\nOWN is the budgeted figure. GPU and LIBS are shared, hardware-dependent\n'
printf 'and largely evictable; see ARCHITECTURE.md §11.\n'

if [[ "${1:-}" == "-v" ]]; then
  printf '\nTop mappings by PSS:\n'
  for entry in $BUDGETS; do
    for pid in $(pids_for "${entry%%:*}"); do
      printf '  %s (pid %s):\n' "${entry%%:*}" "$pid"
      awk '
        /^[0-9a-f]+-[0-9a-f]+ / { n = ($6=="" ? "[anon]" : $6) }
        /^Pss:/ { p[n] += $2 }
        END { for (k in p) if (p[k] > 1024) printf "   %8.1f MB  %s\n", p[k]/1024, k }
      ' "/proc/$pid/smaps" 2>/dev/null | sort -rn
    done
  done
fi

exit $over
