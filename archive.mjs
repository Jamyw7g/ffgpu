// The compiler returns short, flat filenames. A stored ZIP keeps every shader,
// header, binary asset and manifest together without a network dependency.
const table = Uint32Array.from({length: 256}, (_, byte) => {
  for (let i = 0; i < 8; i++) byte = (byte >>> 1) ^ (byte & 1 ? 0xedb88320 : 0);
  return byte;
});

function checksum(bytes) {
  let crc = 0xffffffff;
  for (const b of bytes) crc = (crc >>> 8) ^ table[(crc ^ b) & 255];
  return (crc ^ 0xffffffff) >>> 0;
}

function record(length, fields) {
  const view = new DataView(new ArrayBuffer(length));
  for (const [offset, value, width = 2] of fields) {
    if (width === 2) view.setUint16(offset, value, true);
    else view.setUint32(offset, value, true);
  }
  return view.buffer;
}

export function archive(files) {
  const local = [], directory = [], utf8 = new TextEncoder();
  let offset = 0, size = 0;
  if (files.size > 65535) throw new Error("Too many files");
  for (const [name, data] of files) {
    if (!/^[\w-][\w.-]*$/.test(name)) throw new Error("Invalid package filename");
    const label = utf8.encode(name);
    const fields = [[0, 20], [2, 0x800], [8, 33], [10, checksum(data), 4],
                    [14, data.length, 4], [18, data.length, 4], [22, label.length]];
    const shifted = n => fields.map(([pos, ...rest]) => [pos + n, ...rest]);
    local.push(record(30, [[0, 0x04034b50, 4], ...shifted(4)]), label, data);
    directory.push(record(46, [[0, 0x02014b50, 4], [4, 20], ...shifted(6),
                                   [42, offset, 4]]), label);
    offset += 30 + label.length + data.length;
    size += 46 + label.length;
  }
  const end = record(22, [[0, 0x06054b50, 4], [8, files.size], [10, files.size],
                          [12, size, 4], [16, offset, 4]]);
  return new Blob([...local, ...directory, end], {type: "application/zip"});
}
