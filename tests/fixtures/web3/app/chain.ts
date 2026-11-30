export function sinkNode() {
  return 1;
}

export function viaShort() {
  return sinkNode();
}

export function viaLongEnd() {
  return sinkNode();
}

export function viaLongStart() {
  return viaLongEnd();
}

export function hubTop() {
  viaShort();
  viaLongStart();
}

export function hubBottom() {
  viaLongStart();
  viaShort();
}
