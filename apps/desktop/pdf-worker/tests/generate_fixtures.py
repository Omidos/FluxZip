"""Generate only synthetic PDFs for the standalone proof; no user files."""
from pathlib import Path
import zlib, io
from reportlab.pdfgen import canvas
from pypdf import PdfReader, PdfWriter
from pypdf.generic import NameObject, TextStringObject, RectangleObject
ROOT=Path(__file__).parent/"fixtures";ROOT.mkdir(exist_ok=True)
def pages(name,texts):
 b=io.BytesIO(); c=canvas.Canvas(b,pagesize=(300,400),pageCompression=0)
 for t in texts:c.drawString(40,350,t);c.showPage()
 c.save();w=PdfWriter()
 for p in PdfReader(io.BytesIO(b.getvalue())).pages:w.add_page(p)
 if name=="a":
  w.pages[2].rotate(90);w.pages[2].cropbox=RectangleObject([10,20,280,380])
 with (ROOT/f"{name}.pdf").open("wb") as f:w.write(f)
pages("a",["Alpha synthetic","Beta synthetic","Gamma synthetic"])
pages("b",["Delta synthetic","Epsilon synthetic"])
for name,password in [("encrypted","synthetic-example-password"),("encrypted_empty","")]:
 w=PdfWriter();w.append(str(ROOT/"a.pdf"));w.encrypt(password,owner_password="synthetic-owner")
 with (ROOT/f"{name}.pdf").open("wb") as f:w.write(f)
# External stream reference: never read the path, even if a parser tried.
w=PdfWriter();w.append(str(ROOT/"b.pdf"));w.pages[0]["/Contents"].get_object()[NameObject("/F")]=TextStringObject("/synthetic-missing-file")
with (ROOT/"external.pdf").open("wb") as f:w.write(f)
# Build a minimal PDF with bounded synthetic compressed content, containing
# an expansion beyond the 8MiB limit. No file/network reference.
def raw_pdf(name,content,filter_dict=b"",kids=b"3 0 R"):
 objects=[
  b"<< /Type /Catalog /Pages 2 0 R >>",
  b"<< /Type /Pages /Kids [ "+kids+b" ] /Count 1 /MediaBox [0 0 300 400] >>",
  b"<< /Type /Page /Parent 2 0 R /Resources << >> /Contents 4 0 R >>",
  b"<< /Length "+str(len(content)).encode()+b" "+filter_dict+b" >>\nstream\n"+content+b"\nendstream",
 ]
 data=bytearray(b"%PDF-1.7\n");offsets=[0]
 for i,o in enumerate(objects,1):
  offsets.append(len(data));data.extend(str(i).encode()+b" 0 obj\n"+o+b"\nendobj\n")
 xref=len(data);data.extend(b"xref\n0 5\n0000000000 65535 f \n")
 for off in offsets[1:]:data.extend(f"{off:010d} 00000 n \n".encode())
 data.extend(b"trailer\n<< /Size 5 /Root 1 0 R >>\nstartxref\n"+str(xref).encode()+b"\n%%EOF\n")
 (ROOT/name).write_bytes(data)
raw_pdf("bomb.pdf",zlib.compress(b" "*(9*1024*1024)),b"/Filter /FlateDecode")
raw_pdf("nested_bomb.pdf",zlib.compress(zlib.compress(b" "*(9*1024*1024))),b"/Filter [/FlateDecode /FlateDecode]")
raw_pdf("cycle.pdf",b"q Q",kids=b"2 0 R")
# Small valid compressed content (no fonts needed) exercises accepted Flate.
raw_pdf("flate.pdf",zlib.compress(b"q Q"),b"/Filter /FlateDecode")
# PDF action in the source page dictionary and catalog is deliberately not
# copied; an action key reachable through selected resources is rejected.
from pypdf.generic import DictionaryObject
w=PdfWriter();w.append(str(ROOT/"b.pdf"))
action=DictionaryObject({NameObject("/S"):NameObject("/JavaScript"),NameObject("/JS"):TextStringObject("synthetic-inert-marker")})
w.pages[0][NameObject("/AA")]=DictionaryObject({NameObject("/O"):action})
w._root_object[NameObject("/OpenAction")]=action
with (ROOT/"actions.pdf").open("wb") as f:w.write(f)
w=PdfWriter();w.append(str(ROOT/"b.pdf"));w.pages[0]["/Resources"].get_object()[NameObject("/JS")]=TextStringObject("synthetic-reachable-action")
with (ROOT/"reachable_action.pdf").open("wb") as f:w.write(f)
# Independent compressed object-stream PDF (valid and bomb variants).
# Page #3 is stored in ObjStm #5; XRef #6 identifies it as type 2.
def object_stream(name,expanded_size):
 page=b"3 0 << /Type /Page /Parent 2 0 R /MediaBox [0 0 300 400] /Resources << >> /Contents 4 0 R >>"
 compressed=zlib.compress(page+b" "*expanded_size)
 objects={
  1:b"<< /Type /Catalog /Pages 2 0 R >>",
  2:b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
  4:b"<< /Length 3 >>\nstream\nq Q\nendstream",
  5:b"<< /Type /ObjStm /N 1 /First 4 /Filter /FlateDecode /Length "+str(len(compressed)).encode()+b" >>\nstream\n"+compressed+b"\nendstream",
 }
 data=bytearray(b"%PDF-1.5\n");offsets={}
 for i,o in objects.items():offsets[i]=len(data);data.extend(f"{i} 0 obj\n".encode()+o+b"\nendobj\n")
 offsets[6]=len(data)
 entries=bytearray([0,0,0,0,0,255,255])
 for i in range(1,7):
  if i==3:entries.extend(bytes([2])+int(5).to_bytes(4,"big")+int(0).to_bytes(2,"big"))
  else:entries.extend(bytes([1])+offsets[i].to_bytes(4,"big")+int(0).to_bytes(2,"big"))
 data.extend(b"6 0 obj\n<< /Type /XRef /Size 7 /Root 1 0 R /W [1 4 2] /Length "+str(len(entries)).encode()+b" >>\nstream\n"+entries+b"\nendstream\nendobj\nstartxref\n"+str(offsets[6]).encode()+b"\n%%EOF\n")
 (ROOT/name).write_bytes(data)
object_stream("object_stream.pdf",0)
object_stream("object_stream_bomb.pdf",9*1024*1024)
