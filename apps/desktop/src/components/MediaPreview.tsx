import {useCallback,useEffect,useRef,useState} from "react";
import "./media-preview.css";

const MAX_MEDIA_BYTES=4*1024*1024;
const audioTypes=new Set(["audio/wav","audio/mpeg"]);
type Props={mime?:string;bytes:number[];sv:boolean;name:string};

export function MediaPreview({mime,bytes,sv,name}:Props){
  const media=useRef<HTMLMediaElement|null>(null);
  const [url,setUrl]=useState<string|null>(null);
  const [status,setStatus]=useState<"loading"|"ready"|"unsupported"|"failed">("loading");

  useEffect(()=>{
    // URLs and MIME values never originate from the filename, file content,
    // a playlist, external service, or arbitrary rendered metadata.
    let objectUrl:string|undefined;
    setUrl(null);setStatus("loading");
    const allowed=audioTypes.has(mime??"");
    const support=allowed&&typeof mime==="string"&&document.createElement("audio").canPlayType(mime)!=="";
    if(!support || !Array.isArray(bytes) || bytes.length===0 || bytes.length>MAX_MEDIA_BYTES ||
        bytes.some(b=>!Number.isInteger(b)||b<0||b>255)){
      setStatus("unsupported");return;
    }
    try{
      objectUrl=URL.createObjectURL(new Blob([Uint8Array.from(bytes)],{type:mime}));
      setUrl(objectUrl);
    }catch{setStatus("failed");return;}
    return ()=>{
      // Capture the active element if it is still mounted; removing src aborts
      // decoding/playback and releases the resource before revoking the URL.
      const el=media.current;
      if(el && el.getAttribute("src")===objectUrl){
        el.pause();el.removeAttribute("src");el.load();
      }
      URL.revokeObjectURL(objectUrl!);
    };
  },[mime,bytes]);

  // Each selected source gets a fresh media element; stop the old one.
  const attach=useCallback((el:HTMLMediaElement|null)=>{
    const previous=media.current;
    if(previous&&previous!==el){
      previous.pause();previous.removeAttribute("src");previous.load();
    }
    media.current=el;
  },[]);
  const common={
    ref:attach,src:url??undefined,controls:true,preload:"metadata" as const,
    autoPlay:false,controlsList:"nodownload noremoteplayback",disableRemotePlayback:true,
    onLoadedMetadata:()=>setStatus("ready"),
    onError:()=>setStatus("failed"),
    "aria-label":name,
  };
  return <section className="media-preview" onKeyDown={e=>e.stopPropagation()} aria-label={sv?"Medieförhandsvisning":"Media preview"}>
    <div className="media-preview-player">
      {url&&status!=="unsupported"&&<audio {...common}/>}
      {status==="loading"&&<p role="status">{sv?"Läser mediefilen…":"Loading media…"}</p>}
      {status==="unsupported"&&<p role="alert">{sv?"Formatet eller kodeket stöds inte för förhandsvisning på den här enheten.":"This format or codec is not supported for preview on this device."}</p>}
      {status==="failed"&&<p role="alert">{sv?"Mediefilen kunde inte avkodas. Den kan vara skadad eller använda ett kodek som saknas.":"Could not decode the media file. It may be damaged or use an unsupported codec."}</p>}
    </div>
    <p className="media-preview-note">{sv?"Lokalt ljud (Linux) · PCM WAV / MP3 · högst 4 MiB":"Linux local audio · PCM WAV / MP3 · up to 4 MiB"}</p>
  </section>;
}
